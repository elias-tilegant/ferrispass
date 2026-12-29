//! No type of the model holds a password, a one-time code or the value of a
//! protected field somebody added.
//!
//! [`texts`] takes every type of the model apart, field by field and without
//! `..`. A new field does not compile here until somebody says whether it
//! holds text, and a text that is a secret fails the test below.

use std::rc::Rc;
use std::time::Instant;

use super::super::apart::{Advised, Before, Differing, Leaving, Seen};
use super::super::differences::{
    DifferenceLine, DifferenceRow, OnThePage, Picture, ShownSide, Undecided,
};
use super::super::files::Unfolded;
use super::super::folders::Deleted;
use super::super::versions;
use super::clock::{Reveal, Step, Undo};
use super::index::{Folder, Index, Indexed};
use super::*;
use crate::app::read::KnownVault;
use crate::keepass::{VersionPart, append_version};
use crate::ui::ds::components::main_window::TileLetter;
use crate::ui::vm::security::said;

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

    fn narrow(&mut self, to: &Option<Narrow>) {
        if let Some(Narrow::Tag(tag)) = to {
            self.say(tag);
        }
    }

    fn may_say(&mut self, text: &Option<SharedString>) {
        if let Some(text) = text {
            self.say(text);
        }
    }

    fn key(&mut self, key: &EntryKey) {
        let EntryKey { vault: _, id } = key;
        self.say(id);
    }

    fn window(&mut self, vm: &MainWindowVm) {
        let MainWindowVm {
            place,
            query,
            filter,
            choice,
            follow: _,
            leaving,
            naming,
            unfolded_for_a_drag,
            before_search,
            vault,
            places,
            index,
            sidebar,
            marked,
            list,
            page,
            builds: _,
            reveal,
            sides,
            undo,
            question,
            versions,
            unfolded,
            confirmed,
            said_evening: _,
            care,
            offered,
        } = vm;
        // What a signed list of versions says of itself.
        if let Some(update) = offered {
            self.say(&update.version);
        }
        self.care(care);
        for ShownSide {
            what,
            side: _,
            until: _,
        } in sides
        {
            self.say(format!("{what:?}"));
        }
        if let Some(versions) = versions {
            self.versions(versions);
        }
        // Which version, and how many of its files.
        let _: &Option<Unfolded> = unfolded;
        self.place(place);
        if let Marked::TheMatch(Some(place)) = marked {
            self.place(place);
        }
        self.say(query);
        self.narrow(filter);
        for choice in choice.iter().chain(before_search) {
            self.choice(choice);
        }
        leaving.iter().for_each(|key| self.key(key));
        self.naming(naming);
        unfolded_for_a_drag.iter().for_each(|id| self.say(id));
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
                naming,
                unfolded_for_a_drag,
                news,
                care: _,
            } = key;
            self.may_say(&news.as_ref().map(NewsLine::words));
            self.place(place);
            self.vaults(vaults);
            self.naming(naming);
            unfolded_for_a_drag.iter().for_each(|id| self.say(id));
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
                unsaved: _,
                asked: _,
                question: _,
                versions: _,
                unfolded,
                several_vaults: _,
                used: _,
                vaults,
                evening: _,
                says_evening: _,
            } = key;
            self.list_key(list);
            let _: &Option<Unfolded> = unfolded;
            choice.iter().for_each(|choice| self.choice(choice));
            self.vaults(vaults);
            self.page(page);
        }
        if let Some(Reveal {
            key,
            field,
            version: _,
            until: _,
        }) = reveal
        {
            self.key(key);
            self.field_id(field);
        }
        if let Some(Undo { steps, until: _ }) = undo {
            for step in steps {
                match step {
                    Step::Trashed { key, place } => {
                        self.key(key);
                        place.iter().for_each(|place| self.place(place));
                    }
                    Step::Moved { key, from, to } => {
                        self.key(key);
                        self.say(from);
                        self.say(to);
                    }
                }
            }
        }
        if let Some(Asked { key, vault: _ }) = question.as_ref().map(Question::about) {
            self.key(key);
        }
        // Digests, and which vault each of them belongs to.
        let _: &Confirmed = confirmed;
    }

    fn place(&mut self, place: &Place) {
        match place {
            Place::Group(id) => self.say(id),
            Place::Tag(tag) => self.say(tag),
            Place::AllItems
            | Place::Favorites
            | Place::RecentlyUsed
            | Place::Trash
            | Place::TotpEnabled => {}
        }
    }

    fn naming(&mut self, naming: &Option<Naming>) {
        match naming {
            None | Some(Naming::New { inside: None }) => {}
            Some(Naming::New { inside: Some(id) } | Naming::Folder(id)) => self.say(id),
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
        for KnownVault {
            path,
            standing: _,
            signed_out: _,
            decides: _,
            shared: _,
        } in vaults
        {
            self.say(path.to_string_lossy());
        }
    }

    fn index(&mut self, index: &Rc<Index>) {
        let Index {
            id: _,
            trash_is_off: _,
            entries,
            live: _,
            folders,
            heads: _,
            deleted,
            deleted_at,
            by_key,
            folder_at,
            ways: _,
            expiries: _,
        } = &**index;
        deleted_at.keys().for_each(|key| self.key(key));
        folder_at.keys().for_each(|id| self.say(id));
        for Deleted {
            key,
            own_name,
            holds: _,
        } in deleted
        {
            self.key(key);
            self.say(own_name);
        }
        by_key.keys().for_each(|key| self.key(key));
        for Folder {
            id,
            own_name,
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
            self.say(own_name);
        }
        for entry in entries {
            let Indexed {
                key,
                folder: _,
                kind: _,
                own_title,
                user,
                hides_user: _,
                address,
                sid,
                client,
                role: _,
                line,
                production: _,
                // A digest.
                target: _,
                program,
                way_in: _,
                icon: _,
                starred: _,
                in_trash: _,
                deleted_with: _,
                has_password: _,
                has_code: _,
                times: _,
                in_lines: _,
                line_at: _,
                tags,
            } = entry;
            self.key(key);
            tags.iter().for_each(|tag| self.say(tag));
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

    fn letter(&mut self, letter: &Option<TileLetter>) {
        if let Some(letter) = letter {
            self.say(letter.as_str());
        }
    }

    fn sidebar(&mut self, sidebar: &SidebarVm) {
        let SidebarVm {
            rows,
            groups: _,
            vault,
            shared: _,
            sync: _,
            sync_text,
            news,
        } = sidebar;
        self.may_say(&news.as_ref().map(NewsLine::words));
        self.say(vault);
        self.may_say(sync_text);
        for row in rows.iter() {
            let SidebarRow {
                zone: _,
                item,
                name,
                indent: _,
                count: _,
                words,
                current: _,
                shown: _,
                shared: _,
                end: _,
                naming: _,
                among: _,
            } = row;
            self.may_say(words);
            match item {
                SidebarItem::Head(Some(Adds::Folder(Some(id)))) => self.say(id),
                SidebarItem::Head(None | Some(Adds::Folder(None) | Adds::Vault))
                | SidebarItem::NewFolder
                | SidebarItem::AddVault
                | SidebarItem::Draft
                | SidebarItem::Differences
                | SidebarItem::Security => {}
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
            vault,
            place,
            query,
            filter,
            used: _,
            day: _,
            expired: _,
            // The page it came from, which `care` reads.
            apart: _,
        } = key;
        self.say(vault);
        self.place(place);
        self.say(query);
        self.narrow(filter);
    }

    fn list(&mut self, list: &ListVm) {
        let ListVm { head, items } = list;
        let ListHead {
            name,
            count: _,
            number: _,
            searching: _,
            scope,
            kinds,
            more,
            more_left_out: _,
        } = head;
        self.say(name);
        self.may_say(scope);
        for KindCount {
            to,
            word,
            count: _,
            chosen: _,
        } in kinds.iter().chain(more)
        {
            self.say(word);
            self.narrow(to);
        }
        for item in items.iter() {
            match item {
                ListItem::Head(name) => self.say(name),
                ListItem::Entry(row) => self.row(row),
                ListItem::Folder(row) => {
                    let FolderRow {
                        key,
                        name,
                        holds: _,
                    } = &**row;
                    self.key(key);
                    self.say(name);
                }
                ListItem::Difference(row) => {
                    let DifferenceRow {
                        key,
                        picture,
                        line,
                        is_meant: _,
                        is_saved: _,
                    } = &**row;
                    self.key(key);
                    self.difference(line);
                    if let Some(Picture {
                        kind: _,
                        sid,
                        icon: _,
                        letter,
                        production: _,
                    }) = picture
                    {
                        self.sid(sid);
                        self.say(format!("{letter:?}"));
                    }
                }
                ListItem::End(ListEnd {
                    does: _,
                    words,
                    verb,
                    first: _,
                }) => {
                    self.say(words);
                    self.may_say(verb);
                }
            }
        }
    }

    fn difference(&mut self, line: &DifferenceLine) {
        let DifferenceLine {
            thing: _,
            name,
            what,
            from,
            says,
        } = line;
        [name, what, says].into_iter().for_each(|it| self.say(it));
        self.may_say(from);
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
            letter,
            starred: _,
            apart,
            folder,
            client,
            user,
        } = row;
        if let Some(ApartRow {
            vault,
            shared: _,
            names_vault: _,
            says,
            done: _,
        }) = apart
        {
            self.say(vault);
            self.may_say(says);
        }
        self.letter(letter);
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

    fn versions(&mut self, versions: &versions::Versions) {
        let versions::Versions {
            key,
            most: _,
            open: _,
            read,
            changed: _,
            asks: _,
            edit_waits: _,
        } = versions;
        self.key(key);
        let read = read.iter().flat_map(|read| &read.list.list);
        for part in read.flat_map(|version| &version.changed_after.parts) {
            if let VersionPart::Field(name) = part {
                self.say(name);
            }
        }
    }

    fn versions_page(&mut self, page: &VersionsPage) {
        let VersionsPage {
            key,
            page,
            shows,
            seen: _,
        } = page;
        self.key(key);
        self.entry(page);
        match shows {
            Shows::List(VersionList {
                now,
                rows,
                left_out: _,
                changed: _,
            }) => {
                let NowLine {
                    day,
                    time,
                    what,
                    says,
                } = now;
                self.may_say(time);
                [day, what, says]
                    .into_iter()
                    .for_each(|text| self.say(text));
                for row in rows {
                    let VersionLine {
                        number: _,
                        day,
                        time,
                        what,
                        says,
                    } = row;
                    self.may_say(time);
                    [day, what, says]
                        .into_iter()
                        .for_each(|text| self.say(text));
                }
            }
            Shows::One(OneVersion { number: _, back }) => match back {
                WayBack::None(why) => self.say(why),
                WayBack::Offered {
                    label,
                    says,
                    asks: _,
                } => {
                    self.say(label);
                    self.say(says);
                }
                WayBack::Asks(question) => self.say(question),
            },
        }
    }

    fn page(&mut self, page: &Page) {
        match page {
            Page::Entry(entry) => self.entry(entry),
            Page::Versions(page) => self.versions_page(page),
            Page::Folder(page) => {
                let FolderPage {
                    key,
                    name,
                    holds: _,
                    in_trash: _,
                    vault,
                } = &**page;
                self.key(key);
                for text in [name, vault, &page.what(), &page.question()] {
                    self.say(text);
                }
            }
            Page::NothingSelected(NothingSelected {
                fresh: _,
                offers,
                holds: _,
                asleep: _,
                hint,
            }) => {
                self.say(hint);
                for Offered { word, rows } in offers {
                    self.say(word);
                    rows.iter().for_each(|row| self.row(row));
                }
            }
            Page::NewVault | Page::NoFavorites | Page::Apart => {}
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
            letter,
            production: _,
            what,
            folder,
            vault,
            starred: _,
            in_trash: _,
            notice,
            undecided,
            first_step,
            question,
            action,
            second,
            fields,
            line,
            left_out,
            facts,
            files,
            notes,
            changed,
            earlier_versions,
        } = entry;
        let FileLines {
            lines,
            more,
            as_of: _,
        } = files;
        self.may_say(more);
        for line in lines {
            let FileLine {
                id:
                    FileId {
                        at: _,
                        start: given,
                        is_cut: _,
                        number: _,
                    },
                name,
                is_empty: _,
            } = line;
            self.say(given);
            self.say(name);
        }
        self.key(key);
        self.sid(sid);
        self.letter(letter);
        for text in [title, vault] {
            self.say(text);
        }
        for text in [what, folder, notes, changed, earlier_versions] {
            self.may_say(text);
        }
        if let Some(ProductionQuestion {
            word,
            asks,
            about,
            says,
        }) = question
        {
            for text in [word, asks, about, says] {
                self.say(text);
            }
        }
        if let Some(notice) = notice {
            self.say(notice.text());
            self.may_say(&notice.verb());
        }
        if let Some(Undecided {
            thing: _,
            headline,
            says,
        }) = undecided
        {
            self.say(headline);
            says.iter().for_each(|sentence| self.say(sentence));
        }
        if let Some(FirstStep { key, name }) = first_step {
            self.key(key);
            self.say(name);
        }
        if let Some(MainAction {
            does: _,
            label,
            lacks: _,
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
                FieldValue::Secret => {}
                FieldValue::Code { period } => {
                    let _: &Option<std::time::Duration> = period;
                }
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
                left_out: _,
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
            warns: _,
        } in left_out.iter().chain(facts)
        {
            self.say(label);
            self.say(value);
        }
    }

    /// The pages "Security", "When someone leaves" and "Differences".
    fn care(&mut self, care: &Care) {
        let Care {
            shown: _,
            security,
            leaving,
            advised,
            differences,
            asked,
            // `differences_at_once` looks through its page.
            at_once: _,
            // So does `differences_decided`.
            decided: _,
            before,
            came_back: _,
            back_to,
        } = care;
        for Before {
            shown: _,
            query,
            filter,
            before_search,
            choice,
            list,
        } in before
        {
            self.say(query);
            self.narrow(filter);
            for choice in choice.iter().chain(before_search) {
                self.choice(choice);
            }
            if let Some((key, list)) = list {
                self.list_key(key);
                self.list(list);
            }
        }
        let page = security.vm().into_iter();
        page.flat_map(|page| said::on_the_page(page))
            .for_each(|text| self.say(text));
        if let Some(Leaving {
            key: _,
            stamp: _,
            seen,
            page,
        }) = leaving
        {
            let texts = said::when_someone_leaves(page);
            texts.into_iter().for_each(|text| self.say(text));
            if let Some(Seen {
                entries: _,
                file: _,
                shared: _,
                last_day: _,
                master_key_changed_at: _,
                name,
            }) = seen
            {
                self.say(name);
            }
        }
        if let Some(Differing {
            vault: _,
            language: _,
            mark: _,
            page,
        }) = differences
        {
            // The rows are in the list.
            self.say(&page.line);
            self.say(&page.in_short);
        }
        if let Some(OnThePage {
            vault: _,
            key,
            // Ids, and the name of a setting another program has made up. The
            // question has the same.
            thing: _,
            language: _,
            today: _,
            mark: _,
            number: _,
            // Numbers no secret can be read from, and reasons.
            about: _,
            page,
        }) = asked
        {
            self.key(key);
            for said in super::differences::everything_said(page) {
                self.say(&said);
            }
        }
        let Advised {
            about,
            notice,
            stale: _,
        } = advised;
        if let Some((key, _, _)) = about {
            self.key(key);
        }
        let notice = notice.iter().flat_map(said::in_a_notice);
        notice.for_each(|text| self.say(text));
        self.say(format!("{back_to:?}"));
    }

    fn field_id(&mut self, field: &FieldId) {
        match field {
            FieldId::Custom(key) => self.say(key.as_str()),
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
                .tagged("Umzug")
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
                .url(&format!("ssh://root:{}#x@host.example", mark(28)))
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
        .change_entry(&note, |draft| {
            draft.password = zeroize::Zeroizing::new(mark(26));
        })
        .expect("changed");
    let old = id(&document, "Alt");
    document.delete_entry(&old).expect("deleted");
    document
}

const MARKS: std::ops::RangeInclusive<usize> = 1..=32;

/// Takes the window through everything it can show and gives each state to
/// `look`.
fn tour(mut look: impl FnMut(&MainWindowVm, &str)) {
    let mut window = open(full_of_secrets());
    window.state.set_status_for_test(
        SaveStatus::Failed(mark(27).as_str().into()),
        SyncStatus::Reconnect,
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
    window.search("");
    window.go_to(Place::AllItems);
    for to in [Narrow::Tag("Umzug".into()), Narrow::WithCode] {
        window.vm.narrow(Some(to));
        window.refresh();
        look(&window.vm, "narrowed");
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
                    "secret {number} in \"{state}\""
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
                "Umzug",
            ] {
                assert!(!printed.contains(name), "{name} in \"{state}\"");
            }
        }
    });
}

/// The words of a button are what the person reads, a system and a program
/// among them. A log gets what it does.
#[test]
fn debug_of_a_button_names_no_system_and_no_program() {
    let mut window = open(vault(|root| {
        folder(root, "Werk", |werk| {
            let system = |title| new(title).login("N.WEISS").server("nhp.example");
            system("NHP 100").field("SAP_CLIENT", "100").add(werk);
            new("Zugang")
                .login("nora")
                .field("REMOTE_CLIENT", "GlobalProtect")
                .add(werk);
        });
    }));
    window.around.typing = true;
    for (path, name) in [("Werk/NHP 100", "NHP"), ("Werk/Zugang", "GlobalProtect")] {
        window.pick(path);
        let action = window.entry().action.as_ref().expect("an action");
        assert!(action.label.contains(name), "{path}");
        let printed = format!("{action:?}");
        assert!(!printed.contains(name), "{path}");
        assert!(printed.contains(&format!("{:?}", action.does)), "{path}");
        if let Some(second) = &window.entry().second {
            assert_eq!(
                format!("{second:?}"),
                format!("SecondAction({:?})", second.does)
            );
        }
    }

    // The question names the system, who signs in, and the folder it is in.
    window.pick("Werk/NHP 100");
    let now = std::time::Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, now), Press::Asked);
    window.refresh();
    let question = window.entry().question.as_ref().expect("a question");
    let said = format!("{}{}{}", question.about, question.asks, question.says);
    assert!(said.contains("NHP") && said.contains("N.WEISS") && said.contains("Werk"));
    assert_eq!(format!("{question:?}"), "ProductionQuestion");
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
/// to show them, as quick access does. Password and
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
            "User name, 4711",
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

// ------------------------------ what no mark in the vault says --

/// A password in the forms below, and the seed of a one-time code.
const PASSWORD: &str = "geheim";
const SEED: &str = "JBSWY3DPEHPK3PXP";

/// Every text of a window that shows one entry in every way there is.
fn texts_with(entry: New) -> Vec<String> {
    let mut window = open(vault(|root| {
        folder(root, "Werk", |werk| {
            entry.add(werk);
        });
    }));
    window.around.typing = true;
    window.go_to_folder("Werk");
    let mut all = texts(&window.vm);
    window.vm.pick_first();
    window.refresh();
    all.extend(texts(&window.vm));
    window.vm.press(PressedBy::Click, Instant::now());
    window.refresh();
    all.extend(texts(&window.vm));
    // The same as an earlier version of itself.
    window.change(|document| {
        document.synced_for_test(|database| {
            let id = database.iter_all_entries().next().expect("it").id();
            append_version(&mut database.entry_mut(id).expect("it"));
        });
    });
    window.vm.answer_no();
    window.refresh();
    window.vm.open_versions();
    window.refresh();
    all.extend(texts(&window.vm));
    window.vm.open_version(0);
    window.refresh();
    assert!(window.vm.open_version_page().is_some(), "its version");
    all.extend(texts(&window.vm));
    window.vm.close_versions();
    window.refresh();
    let key = window.vm.selected().expect("selected").clone();
    window.state.use_entry_for_test(key.as_str(), super::now());
    window.go_to(Place::Favorites);
    all.extend(texts(&window.vm));
    all
}

/// Every form in which an address or a command carries a password. One that
/// is missing here is a password on the screen, so a new form belongs into
/// this list first.
const WITH_A_PASSWORD: &[&str] = &[
    // The login of an address, whose end not every parser finds.
    "https://nora:geheim@host.example/start",
    "https://nora%3Ageheim@host.example",
    "https://geheim@git.example/nora/repo.git",
    "https://nora:geheim/x@host.example",
    "https://nora:12/geheim@host.example",
    "https://ge.geheim/x@host.example",
    "https://my.geheim:12/secret@host.example",
    "https://nora@my.geheim/x@host.example",
    "https://sec/geheim@host.example",
    "https://sec?geheim@host.example",
    "https://sec#geheim@host.example",
    "https://sec\\geheim@host.example",
    "https://geheim/@host.example",
    "https://nora:ge geheim@host.example",
    "https:/nora:geheim@host.example",
    "https:nora:geheim@host.example",
    "//nora:geheim@host.example",
    "nora:geheim@host.example",
    "nora%3Ageheim@host.example",
    "root:geheim@mw-db02:22",
    "root:ge geheim@mw-db02:22",
    "scott/geheim@db.example",
    "ssh://root:geheim@mw-db02:22",
    "redis://:geheim@cache.example/0",
    "postgresql://nora:geheim@db.example/shop",
    "smb://WERK;nora:geheim@files.example/share",
    // What is called a secret behind the host.
    "https://b.example/start?token=geheim",
    "https://b.example/start?lang=de&key=geheim",
    "https://b.example/start?sig=geheim",
    "https://b.example/start?code=geheim",
    "https://b.example/start?X-Amz-Signature=geheim",
    "https://b.example/start;jsessionid=geheim",
    "https://b.example/#access_token=geheim",
    "https://b.example/go?to=https%3A%2F%2Fa.example%2F%3Ftoken%3Dgeheim",
    "https://b.example/reset-password/geheim4711",
    "b.example/start?token=geheim",
    "sap-erp.corp:8000/sap/bc/gui?sap-password=geheim#x",
    "https://host.example:99999/?api_key=geheim",
    "https://{S:HOST}/api?token=geheim",
    "https://n.weiss:geheim@:bad?token=geheim",
    "ssh://host.example/srv?key=geheim",
    "ftp://host.example/;pw=geheim",
    "sqlserver://db.example;password=geheim",
    // Addresses of databases.
    "jdbc:mysql://db.example/shop?password=geheim",
    "jdbc:sqlserver://db.example:1433;user=sa;password=geheim",
    "jdbc:oracle:thin:scott:geheim@db.example:1521:orcl",
    "jdbc:oracle:thin:scott/geheim@//db.example:1521/orcl",
    "Server=db.example;User Id=sa;Password=geheim",
    "host=db.example user=sa password = geheim",
    "Benutzer: nora, Passwort: geheim",
    // Commands, with and without KeePass's scheme for them.
    "cmd://putty.exe -ssh root@mw-db02 -pw geheim",
    "cmd://mstsc.exe /v:host.example /p:geheim",
    "mysql --password geheim -h db.example",
    "mysql -uroot -pgeheim",
    "curl -u nora:geheim host.example",
    "sapshcut -system=NHP -user=NORA -pw=geheim",
    // A route through SAProuters with a password for one of them.
    "/H/saprouter.example/S/3299/W/geheim/H/nhp.example",
    "/H/saprouter.example/P/geheim/H/nhp.example/S/3200",
    // As short as they get.
    "nora:geheim@db",
    "scott/geheim@db",
    "pw=geheim",
    "PIN: geheim",
    "-p geheim",
    "/p:geheim",
    "/W/geheim/H/db",
];

/// Long values nobody made up by hand, with what may not be read of them.
/// Whatever they are called, they open something.
const WITH_A_TOKEN: &[(&str, &str)] = &[
    (
        "https://hooks.example/services/T024/xK9fQ2mZ7rT4vB1n",
        "xK9fQ2mZ7rT4vB1n",
    ),
    (
        "https://b.example/start?a=xK9fQ2mZ7rT4vB1n",
        "xK9fQ2mZ7rT4vB1n",
    ),
    ("b.example/start#xK9f-Q2mZ7r_T4vB1n", "xK9f-Q2mZ7r_T4vB1n"),
    (
        "https://files.example/s/8f14e45f-ceea-467a-9575-1c2b4e6d7f80",
        "8f14e45f-ceea-467a-9575-1c2b4e6d7f80",
    ),
    (
        "https://calendar.example/private-3f2a9c81d7e64b05/basic.ics",
        "3f2a9c81d7e64b05",
    ),
    ("https://b.example/JBSWY3DPEHPK3PXP", SEED),
];

/// The seed of a one-time code, by the name and the value of the field, as
/// other programs write it without marking it as protected.
const WITH_A_SEED: &[(&str, &str)] = &[
    // KeePassXC and KeePassDX; KeePassXC before 2.5 and KeeTrayTOTP.
    ("OTP", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP"),
    ("Otp", "OTPAUTH://totp/x?secret=JBSWY3DPEHPK3PXP"),
    ("TOTP Seed", "JBSWY3DPEHPK3PXP"),
    ("totp seed", "jbsw y3dp ehpk 3pxp"),
    // KeePass.
    ("TimeOtp-Secret", "JBSWY3DPEHPK3PXP!"),
    ("TimeOtp-Secret-Hex", "JBSWY3DPEHPK3PXP!"),
    (" TimeOtp-Secret-Base32", "JBSWY3DPEHPK3PXP"),
    ("TimeOtp-Secret-Base64", "JBSWY3DPEHPK3PXP=="),
    ("HmacOtp-Secret", "JBSWY3DPEHPK3PXP!"),
    ("HmacOtp-Secret-Base32", "JBSWY3DPEHPK3PXP"),
    // KeeOtp and KeeOtp2.
    ("OTP ", "key=JBSWY3DPEHPK3PXP&step=30&size=6"),
    ("Code", "key=JBSWY3DPEHPK3PXP&type=Hotp&counter=1"),
    // 1Password.
    ("one-time password", "JBSWY3DPEHPK3PXP!"),
    ("Einmalpasswort", "JBSWY3DPEHPK3PXP!"),
    ("TOTP_2E1C", "JBSWY3DPEHPK3PXP!"),
    ("OTPAuth", "JBSWY3DPEHPK3PXP!"),
    // Bitwarden.
    ("totp", "JBSWY3DPEHPK3PXP"),
    ("login_totp", "JBSWY3DPEHPK3PXP!"),
    ("Guard", "steam://JBSWY3DPEHPK3PXP"),
    // Google Authenticator: its export, and the key as it is shown to type.
    (
        "Export",
        "otpauth-migration://offline?data=JBSWY3DPEHPK3PXP",
    ),
    ("Schlüssel", "jbsw y3dp ehpk 3pxp"),
    // By hand.
    ("TOTP-Secret", "JBSWY3DPEHPK3PXP!"),
    ("TOTP_Secret", "JBSWY3DPEHPK3PXP!"),
    ("otpSecret", "JBSWY3DPEHPK3PXP!"),
    ("2FA", "JBSWY3DPEHPK3PXP!"),
    ("Zwei-Faktor", "JBSWY3DPEHPK3PXP!"),
    ("Einrichtung", "Neu: otpauth:totp/x?secret=JBSWY3DPEHPK3PXP"),
    ("Einrichtung", "JBSW-Y3DP-EHPK-3PXP"),
    ("Einrichtung", "jbswy3dpehpk3pxp"),
];

/// The one table of all forms: in the address of an entry, in a field
/// somebody added, and in each field of an SAP system or a remote access that
/// the window reads.
#[test]
fn no_form_of_a_password_or_a_seed_is_shown_in_any_field() {
    // Where one is shown, and the number of the form it is written in.
    let mut shown: Vec<(&str, usize)> = Vec::new();
    let mut look = |place: &'static str, at: usize, secret: &str, entry: New| {
        let secret: String = plain(secret);
        let texts = texts_with(entry);
        if texts.iter().any(|text| plain(text).contains(&secret)) {
            shown.push((place, at));
        }
    };
    let system = || new("NHP 100").password("pw").server("nhp.example");
    let seeds = WITH_A_SEED.iter().map(|(_, value)| (*value, SEED));
    for (at, (form, secret)) in WITH_A_PASSWORD
        .iter()
        .map(|form| (*form, PASSWORD))
        .chain(WITH_A_TOKEN.iter().copied())
        .chain(seeds.filter(|(value, _)| !value.ends_with('!')))
        .enumerate()
    {
        look("the address", at, secret, new("Zugang").url(form));
        let remote = new("Werk VPN").url(form);
        look("the portal", at, secret, remote);
        look("a field", at, secret, new("Zugang").field("Raum", form));
        for key in [
            "SAP_HOST",
            "SAP_INSTANCE",
            "SAP_USER",
            "SAP_CLIENT",
            "SAP_LINE",
        ] {
            let mut entry = system();
            entry.fields.retain(|(known, _, _)| known != key);
            look(key, at, secret, entry.field(key, form));
        }
        let remote = new("Werk VPN").login("nora").field("REMOTE_CLIENT", form);
        look("REMOTE_CLIENT", at, secret, remote);
    }
    for (at, (key, value)) in WITH_A_SEED.iter().enumerate() {
        look(key, at, SEED, new("Zugang").field(key, value));
    }
    assert_eq!(shown, []);
}

/// `text` in small letters without spaces and dashes: a seed is the same one
/// however it is written.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|sign| sign.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The vault did not ask for these to be hidden, so nobody may have to look
/// for them. The line says that there is a value, the eye shows it, and a
/// copy reads it by the id of the line, as for a password.
#[test]
fn what_is_hidden_out_of_caution_is_as_easy_to_use_as_a_password() {
    let token = "https://b.example/start?token=geheim";
    let system = || new("NHP 100").login("N.WEISS").field("SAP_INSTANCE", "00");
    let remote = || new("Werk VPN").login("nora");
    let key = |key: &str| FieldId::Custom(key.into());
    for (entry, id, value, name) in [
        (
            new("Portal").field("Handbuch", token),
            key("Handbuch"),
            token,
            "Handbuch, hidden",
        ),
        (
            new("Portal").field("PIN", "0815"),
            key("PIN"),
            "0815",
            "PIN, hidden",
        ),
        (
            new("Portal").url("https://nora:ge/heim@host.example"),
            FieldId::Address,
            "https://nora:ge/heim@host.example",
            "Address, hidden",
        ),
        (
            system().field("SAP_HOST", token),
            key("SAP_HOST"),
            token,
            "Server, hidden",
        ),
        (
            system().field("SAP_USER", token),
            key("SAP_USER"),
            token,
            "SAP user, hidden",
        ),
        (
            remote().field("REMOTE_CLIENT", token),
            key("REMOTE_CLIENT"),
            token,
            "App, hidden",
        ),
    ] {
        let title = entry.title.clone();
        let mut window = open(vault(|root| {
            entry.add(root);
        }));
        window.pick(&title);
        let page = window.entry().clone();
        let lines: Vec<&FieldVm> = page.fields.iter().filter(|field| field.id == id).collect();
        assert_eq!(lines.len(), 1, "{name}");
        assert!(lines[0].is_secret(), "{name}");
        assert_eq!(lines[0].accessible_name(), name);
        let now = Instant::now();
        assert!(
            window.vm.reveal(id.clone(), RevealBy::Button, now),
            "{name}"
        );
        let shown = window.vm.revealed(now).map(|reveal| reveal.field.clone());
        assert_eq!(shown, Some(id.clone()), "{name}");
        let document = window.state.document_for_test();
        let read = match &id {
            FieldId::Custom(key) => document
                .custom_field_value(page.key.as_str(), key.as_str())
                .map(|value| value.to_string()),
            _ => document
                .snapshot()
                .find_entry(page.key.as_str())
                .map(|entry| entry.url.clone()),
        };
        assert_eq!(read.as_deref(), Some(value), "{name}");
    }

    // Where the vault itself asks for it, the page says nothing of a server.
    let mut window = open(vault(|root| {
        system().secret("SAP_HOST", "nhp.example").add(root);
    }));
    window.pick("NHP 100");
    let mut fields = window.entry().fields.iter();
    assert!(!fields.any(|field| field.label == "Server"));
}

/// Fields nobody has marked, by the names people and programs give them. The
/// value looks like nothing.
const CALLED_A_SECRET: &[&str] = &[
    "API Key",
    "API Key (Prod)",
    "api_key_prod",
    "apiKeyV2",
    "API Keys",
    "Access Key EU",
    "AWS_SECRET_ACCESS_KEY",
    "Private Key (SSH)",
    "SSHKey",
    "SSH Keys",
    "ssh-key-hetzner",
    "Pre-shared Key",
    "PSK",
    "JWT",
    "Auth",
    "Bearer",
    "HMAC",
    "HMAC Key 2",
    "Recovery Key (Mac)",
    "Netzwerkschlüssel",
    "Netzwerkschluessel Gast",
    "Lizenzschlüssel Office",
    "WLAN-Schlüssel",
    "Client Secret (Test)",
];

/// Tokens as they come, in a field that says nothing about them. None of them
/// was ever valid.
const TOKENS: &[&str] = &[
    // GitHub, GitLab, Stripe, OpenAI, Anthropic, Slack, Google.
    concat!("gh", "p_9fKq2ZxT7mVb4RcW1nYs8LdJ3hGp6EaUoQi5"),
    concat!("github", "_pat_11AAAAAAA0abcdefghijkl_mnopqrstuvwxyz"),
    concat!("gl", "pat-xY7kQ2mR9tLw4vBn8sZc"),
    concat!("sk_", "live_4eC39HqLyjWDarjtT1zdp7dc"),
    concat!("sk-", "proj-aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY"),
    concat!("sk-", "ant-api03-abcdefghijklmnop"),
    concat!(
        "xo",
        "xb-263594206564-2343594206574-FGqddMF8t08v8N7Oq4i57vs1"
    ),
    concat!("AI", "zaSyD4k9QmX2vB7nR5tL8wZ1cF3hJ6pG0sY"),
    // A JWT, alone and as it is sent, and a login as it is sent.
    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJub3JhIn0.dozjgNryP4J3jVmNHl0w5N",
    "Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJub3JhIn0.dozjgNryP4J3jVmN",
    "Authorization: Basic bm9yYTpnZWhlaW0=",
    "Basic bm9yYTpnZWhlaW0",
    // Hex: 32 signs, 40, 64 and a UUID.
    "4f9a2b8c1d6e3f7a0b5c8d2e9f1a4b6c",
    "da39a3ee5e6b4b0d3255bfef95601890afd80709",
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    "8f14e45f-ceea-467a-9575-1c2b4e6d7f80",
    // AWS, Azure, and what a generator makes.
    concat!("wJalrXUtnFEMI", "/K7MDENG/bPxRfiCYEXAMPLEKEY"),
    "Zk8Q~3xT7mVb4RcW1nYs8LdJ3hGp6EaUoQi5tN",
    "xK9fQ2mZ7rT4vB1n",
    "Zugang für das Skript: xK9fQ2mZ7rT4vB1n, bis März",
    // The key of a program somebody bought.
    "XK9F2-Q2MZ7-7RT4V-VB1N8-H3J6K",
    // At the end of a sentence, and with signs that no host has.
    "Use 4f9a2b8c1d6e3f7a0b5c8d2e9f1a4b6c.",
    "Tenant 8f14e45f-ceea-467a-9575-1c2b4e6d7f80.",
    "4f9a2b8c1d6e3f7a0b5c8d2e9f1a4b6c?",
    "id=4f9a2b8c1d6e3f7a0b5c8d2e9f1a4b6c.prod",
    "xK9fQ2mZ7rT4vB1nLs8Wd3Yp.aBcDeF",
    "4f9a2b8c1d6e3f7a0b5c8d2e9f1a4b6c.x",
    // The other form of Base64, and one with two slashes in a row.
    "a9Bc3DeF1gH2iJ-k4Lm5NoP6qR_s7Tu8VwX9yZ0aBc",
    "a9Bc3DeF1gH2iJ//k4Lm5NoP6qR/s7Tu8VwX9yZ0aBc=",
];

/// What people keep in fields of their own and want to read: hosts, numbers
/// of customers, contracts and devices, and words.
const NO_SECRET: &[&str] = &[
    // Hosts.
    "sapnhpprodserver2",
    "win2019dc01ffm02",
    "SapNhpProdServer2",
    "SapNordhafenProdServer02Berlin",
    "sap-nhp-app01-fra1-prod02",
    "nhp-app01.eu-central-1.compute.example",
    "ec2-3-120-45-67.eu-central-1.compute.amazonaws.com",
    "sapnhp-a7b3c2d4e5f6a7b8.z01.azurefd.net",
    "4f9a2b8c1d6e3f7a0b5c8d2e.apps.example.com:8443",
    "a1b2c3d4e5f6a7b8.corp.local:50000",
    "4F9A2B8C1D6E3F7A0B5C8D2E.example.com",
    "4F9A2B8C1D6E3F7A0B5C8D2E.EXAMPLE.COM",
    "Der Server ist sapnhp-a7b3c2d4e5f6a7b8.z01.azurefd.net.",
    "https://4f9a2b8c1d6e3f7a0b5c8d2e.apps.example.com:8443/login",
    "SapNhpApp01_Fra1_Prod02_Db03_Bck2026",
    "sk-bratislava-01-prod",
    "fritz.box",
    "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
    "00:1B:44:11:3A:B7",
    "00-1B-44-11-3A-B7-00-1C",
    "/usr/sap/NHP/DVEBMGS00/exe",
    "C:\\Program Files\\SAP\\FrontEnd\\SAPgui\\saplogon.exe",
    // Numbers.
    "4711",
    "0020123456",
    "1000234567891234",
    "K-2026-004711",
    "KD-4711-0815-2026-0001",
    "4711-0815-2026-0001",
    "DE44500105175407324931",
    "GB29NWBK60161331926819",
    "DE123456789",
    "6ES7 214-1AG40-0XB0",
    "6ES7214-1AG40-0XB0",
    "SN C02XK1ABJGH5",
    "+49 421 4711-0815",
    "2026-12-24T10:15:00+01:00",
    "v2.14.3-beta.2",
    "SAP_S4HANA_ON-PREMISE_2023_FPS01",
    "NordhafenKundenportalProd2026",
    // Words.
    "Wartungsfenster",
    "Donaudampfschifffahrtsgesellschaft",
    "Basic Authentication",
    "Bearer Token",
    "Frau Weiss, Durchwahl 4711",
];

/// Both ways, by the name and by the value. Hiding too much costs a click,
/// and showing a key cannot be taken back; but a host, a number or a word has
/// to stay readable, or the page becomes a wall of dots.
#[test]
fn a_key_is_hidden_and_a_host_a_number_and_a_word_are_not() {
    let is_hidden = |key: &str, value: &str| {
        let mut window = open(vault(|root| {
            new("Zugang").field(key, value).add(root);
        }));
        window.pick("Zugang");
        match &window.entry().fields[..] {
            [field] => Some(field.is_secret()),
            _ => None,
        }
    };
    let shown: Vec<&&str> = CALLED_A_SECRET
        .iter()
        .filter(|key| is_hidden(key, "Nordhafen") != Some(true))
        .collect();
    assert!(shown.is_empty(), "not hidden: {shown:#?}");
    let shown: Vec<usize> = (0..TOKENS.len())
        .filter(|at| is_hidden("Raum", TOKENS[*at]) != Some(true))
        .collect();
    assert!(shown.is_empty(), "tokens that are not hidden: {shown:?}");
    let hidden: Vec<&&str> = NO_SECRET
        .iter()
        .filter(|value| is_hidden("Raum", value) != Some(false))
        .chain(
            [
                "Key User",
                "Key Account",
                "Keyboard",
                "Auth Method",
                "Monkey",
                "Kundennummer",
                "Vertragsnummer",
                "Author",
                "Autor",
                "Schlüsseldienst",
            ]
            .iter()
            .filter(|key| is_hidden(key, "Nordhafen") != Some(false)),
        )
        .collect();
    assert!(hidden.is_empty(), "hidden for nothing: {hidden:#?}");
}

/// A token somebody put into the place of the address is no host.
#[test]
fn a_token_in_the_place_of_the_address_is_hidden() {
    for (at, token) in TOKENS.iter().enumerate() {
        let texts = texts_with(new("Zugang").url(token));
        assert!(
            !texts
                .iter()
                .any(|text| plain(text).contains(&plain(token)[..12])),
            "token {at}"
        );
    }
    for host in [
        "sapnhpprodserver2",
        "win2019dc01ffm02",
        "sapnhp-a7b3c2d4e5f6a7b8.z01.azurefd.net",
        "d111111abcdef8.cloudfront.net",
        "SapNhpProdServer2",
        "https://4f9a2b8c1d6e3f7a0b5c8d2e.apps.example.com:8443/login",
        "https://a1b2c3d4e5f6a7b8.corp.local:50000",
        "https://4F9A2B8C1D6E3F7A0B5C8D2E.example.com",
        "4F9A2B8C1D6E3F7A0B5C8D2E.example.com:8443/login",
    ] {
        let mut window = open(vault(|root| {
            new("Zugang").url(host).add(root);
        }));
        window.pick("Zugang");
        assert!(!window.entry().fields[0].is_secret(), "{host}");
    }
}

/// What is no secret for certain stays readable.
#[test]
fn a_field_without_a_secret_keeps_its_text() {
    for (key, value) in [
        ("Raum", "4.12: links"),
        ("Kontakt", "nora@example.org"),
        ("Kontakt", "E-Mail: nora@example.org, Tel. 0421 4711"),
        ("Kontakt", "mailto:nora@example.org"),
        ("Handbuch", "https://wiki.example/nhp/start"),
        ("Frage", "Was ist das?"),
        // Addresses that say where, and nothing anybody could use.
        ("Handbuch", "https://b.example/start?a=1"),
        ("Handbuch", "https://b.example/start?lang=de"),
        ("Handbuch", "b.example/start?lang=de&page=2"),
        ("Handbuch", "https://wiki.example/start#teil-2"),
        (
            "Vorgang",
            "https://tickets.example/browse/NHP-4711?filter=offen&seite=2",
        ),
        (
            "Kauf",
            "https://shop.example/de/kaffeemaschine-espresso-automat-2026",
        ),
        (
            "Hilfe",
            "https://help.example/docs/SAP_S4HANA_ON-PREMISE/2023",
        ),
        ("Hilfe", "https://b.example/login/passwort-vergessen"),
        // Words with a short word for a secret in them.
        ("Shipping", "DHL"),
        ("Opinion", "gut"),
        ("Versand", "Shipping: DHL"),
        ("Secretary", "Frau Weiss"),
        ("Key User", "Frau Weiss"),
        ("Kompass", "Norden"),
        ("Spotpreis", "12"),
        ("Hotplug", "ja"),
        ("TimeOtp-Period", "60"),
        ("TimeOtp-Algorithm", "HMAC-SHA-256"),
        ("TOTP Settings", "30;6"),
        ("HmacOtp-Counter", "7"),
        ("Konto", "DE44 5001 0517 5407 3249 31"),
        ("Server", "sapnhpprodserver2"),
        ("Aufgabe", "Wartungsfenster"),
    ] {
        let mut window = open(vault(|root| {
            new("Zugang").field(key, value).add(root);
        }));
        window.pick("Zugang");
        let fields = &window.entry().fields;
        assert_eq!(fields.len(), 1, "{key}: {value}");
        assert_eq!(
            fields[0].accessible_name(),
            format!("{key}, {value}"),
            "{value}"
        );
    }
    let route = "/H/saprouter.example/S/3299/H/nhp.example";
    for host in ["nhp.nordhafen.example", "10.20.0.5", route] {
        let mut window = open(vault(|root| {
            new("NHP 100").password("pw").server(host).add(root);
        }));
        window.pick("NHP 100");
        let facts = &window.entry().facts;
        assert!(facts.iter().any(|fact| fact.value == host), "{host}");
    }
}
