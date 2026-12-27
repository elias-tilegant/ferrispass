//! Tests of the window model, without a window and without a file.
//!
//! Two vaults run through them: a consultant's, with two customers who both
//! have an NHP 100, and a household's, which has never heard of SAP. What
//! holds for one has to read well in the other.

mod apart;
mod builds;
pub(crate) mod differences;
mod differences_at_once;
mod differences_decided;
mod differences_elsewhere;
mod differences_list;
mod differences_many;
mod differences_shown;
mod folders;
mod keys;
mod lines;
mod list;
mod menu;
mod much;
mod page;
mod secrets;
mod sidebar;
mod the_match;
mod versions;
mod way_back;

use std::path::PathBuf;

use chrono::{DateTime, Duration, Local, TimeZone as _};
use keepass::Database;
use keepass::db::{GroupMut, fields};

use super::*;
use crate::app::{SaveStatus, SyncStatus};
use crate::i18n::shown_in;
use crate::keepass::repository::snapshot_from_database;
use crate::keepass::{FAVORITE_TAG, SaveTrouble, VaultDocument};

/// The parent folder does not exist, so nothing could ever be written here.
const VAULT: &str = "/nonexistent/ferrispass-window-tests/Beratung.kdbx";
const OTHER_VAULT: &str = "/nonexistent/ferrispass-window-tests/Privat.kdbx";
const LOCKED_VAULT: &str = "/nonexistent/ferrispass-window-tests/Archiv.kdbx";

/// An entry to put into a vault.
#[derive(Clone, Default)]
struct New {
    title: String,
    user: String,
    password: String,
    url: String,
    notes: String,
    otp: String,
    fields: Vec<(String, String, bool)>,
    tags: Vec<String>,
    expires: Option<DateTime<Local>>,
    changed: Option<DateTime<Local>>,
}

fn new(title: &str) -> New {
    New {
        title: title.into(),
        ..New::default()
    }
}

impl New {
    fn user(mut self, user: &str) -> Self {
        self.user = user.into();
        self
    }

    fn password(mut self, password: &str) -> Self {
        self.password = password.into();
        self
    }

    /// A user and a password, whatever they are.
    fn login(self, user: &str) -> Self {
        self.user(user).password("pw")
    }

    fn url(mut self, url: &str) -> Self {
        self.url = url.into();
        self
    }

    fn notes(mut self, notes: &str) -> Self {
        self.notes = notes.into();
        self
    }

    fn code(mut self) -> Self {
        self.otp = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&issuer=x".into();
        self
    }

    fn field(mut self, key: &str, value: &str) -> Self {
        self.fields.push((key.into(), value.into(), false));
        self
    }

    fn secret(mut self, key: &str, value: &str) -> Self {
        self.fields.push((key.into(), value.into(), true));
        self
    }

    /// What SAP GUI needs to sign in, besides the password.
    fn server(self, host: &str) -> Self {
        self.field("SAP_HOST", host).field("SAP_INSTANCE", "00")
    }

    fn line(self, line: &str) -> Self {
        self.field("SAP_LINE", line)
    }

    fn tagged(mut self, tag: &str) -> Self {
        self.tags.push(tag.into());
        self
    }

    fn starred(mut self) -> Self {
        self.tags.push(FAVORITE_TAG.into());
        self
    }

    fn expires(mut self, at: DateTime<Local>) -> Self {
        self.expires = Some(at);
        self
    }

    fn changed(mut self, at: DateTime<Local>) -> Self {
        self.changed = Some(at);
        self
    }

    fn add(self, group: &mut GroupMut<'_>) -> String {
        let mut entry = group.add_entry();
        entry.set_unprotected(fields::TITLE, self.title);
        entry.set_unprotected(fields::USERNAME, self.user);
        entry.set_unprotected(fields::URL, self.url);
        entry.set_unprotected(fields::NOTES, self.notes);
        if !self.password.is_empty() {
            entry.set_protected(fields::PASSWORD, self.password);
        }
        if !self.otp.is_empty() {
            entry.set_protected(fields::OTP, self.otp);
        }
        for (key, value, protected) in self.fields {
            if protected {
                entry.set_protected(key, value);
            } else {
                entry.set_unprotected(key, value);
            }
        }
        entry.tags = self.tags;
        if let Some(at) = self.expires {
            entry.times.expiry = Some(at.to_utc().naive_utc());
            entry.times.expires = Some(true);
        }
        if let Some(at) = self.changed {
            entry.times.last_modification = Some(at.to_utc().naive_utc());
        }
        entry.id().to_string()
    }
}

/// Fills a new vault.
fn vault(fill: impl FnOnce(&mut GroupMut<'_>)) -> VaultDocument {
    let mut database = Database::new();
    fill(&mut database.root_mut());
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

/// Adds a folder and fills it.
fn folder(group: &mut GroupMut<'_>, name: &str, fill: impl FnOnce(&mut GroupMut<'_>)) {
    let mut folder = group.add_group();
    folder.name = name.into();
    folder.is_expanded = true;
    fill(&mut folder);
}

/// Nordhafen has a VPN, the line "ERP" from development to production, a
/// second line without a name, a portal, a server and a note, in no order.
/// Brenner has an NHP 100 of its own and an incomplete NHQ 100.
fn consultant() -> VaultDocument {
    vault(|root| {
        new("Postfach")
            .login("nora@example.org")
            .url("https://mail.example.org")
            .add(root);
        folder(root, "Nordhafen AG", |nordhafen| {
            new("Wartungsfenster")
                .notes("Sonntags von 2 bis 6 Uhr.")
                .add(nordhafen);
            new("Ticketportal")
                .login("n.weiss")
                .url("https://tickets.nordhafen.example/start")
                .code()
                .add(nordhafen);
            new("NHP 100")
                .login("N.WEISS")
                .server("nhp.nordhafen.example")
                .field("SAP_CLIENT", "100")
                .line("ERP")
                .starred()
                .add(nordhafen);
            new("mw-db02")
                .login("root")
                .url("ssh://mw-db02.nordhafen.example")
                .add(nordhafen);
            new("NHD 100")
                .login("N.WEISS")
                .server("nhd.nordhafen.example")
                .add(nordhafen);
            new("Nordhafen VPN")
                .login("nora.weiss")
                .field("REMOTE_CLIENT", "GlobalProtect")
                .url("https://vpn.nordhafen.example")
                .add(nordhafen);
            new("NHQ 100")
                .login("N.WEISS")
                .server("nhq.nordhafen.example")
                .line("ERP")
                .add(nordhafen);
            new("BWP 200")
                .login("N.WEISS")
                .server("bwp.nordhafen.example")
                .add(nordhafen);
        });
        folder(root, "Brenner GmbH", |brenner| {
            new("NHP 100")
                .login("NWEISS")
                .server("10.20.0.5")
                .add(brenner);
            new("NHQ 100").user("NWEISS").add(brenner);
        });
    })
}

/// Mail and a shop beside the folders "Familie" and "Finanzen", with a Wi-Fi
/// password, a card and a note among them.
fn household() -> VaultDocument {
    vault(|root| {
        new("Mail")
            .login("nora@example.org")
            .url("https://mail.example.org")
            .starred()
            .add(root);
        new("Buchladen")
            .login("nora@example.org")
            .url("https://buch.example")
            .add(root);
        folder(root, "Familie", |family| {
            new("WLAN zu Hause").password("pw").add(family);
            new("Filme")
                .password("pw")
                .url("https://filme.example")
                .add(family);
            new("Alarmanlage")
                .notes("Code steht im Kalender.")
                .add(family);
        });
        folder(root, "Finanzen", |money| {
            new("Sparkasse")
                .login("4711")
                .url("https://bank.example")
                .code()
                .add(money);
            new("Kreditkarte").password("pw").add(money);
        });
    })
}

/// Wednesday, 23 December 2026, 10:30 on the clock on the wall.
fn now() -> DateTime<Local> {
    at(23, 10, 30)
}

/// A time in December 2026.
fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .single()
        .expect("a time that exists once")
}

/// The app with one vault open, the model over it, and what is around it.
struct Window {
    state: AppState,
    vm: MainWindowVm,
    around: Surroundings,
}

fn open(document: VaultDocument) -> Window {
    let mut state = AppState::default();
    state.open_for_test(PathBuf::from(VAULT), document);
    let mut window = Window {
        state,
        vm: MainWindowVm::default(),
        around: Surroundings {
            now: now(),
            sap_gui: SapGui::Installed,
            typing: false,
        },
    };
    window.refresh();
    window
}

impl Window {
    fn refresh(&mut self) -> Refreshed {
        self.vm.refresh(&self.state, &self.around)
    }

    fn list(&self) -> &ListVm {
        self.vm.list().expect("a list")
    }

    fn page(&self) -> &Page {
        self.vm.page().expect("a page")
    }

    fn entry(&self) -> &DetailVm {
        self.page().entry().expect("the page of an entry")
    }

    /// The titles in the order of the list.
    fn titles(&self) -> Vec<&str> {
        self.list().rows().map(|row| row.title.as_ref()).collect()
    }

    /// The list as it reads: heads in brackets, titles without, and deleted
    /// folders with a stroke behind the name.
    fn lines(&self) -> Vec<String> {
        self.list()
            .items
            .iter()
            .map(|item| match item {
                ListItem::Head(name) => format!("[{name}]"),
                ListItem::Entry(row) => row.title.to_string(),
                ListItem::Folder(row) => format!("{}/", row.name),
                ListItem::Difference(row) => format!("{}: {}", row.line.name, row.line.what),
                ListItem::End(end) => format!("> {}", end.words),
            })
            .collect()
    }

    // Who finds nothing here panics where the test asked. What a test looks for
    // can come out of an entry with a password, so no message has it.

    /// The row of an entry, by the path [`Self::key`] takes.
    #[track_caller]
    fn row(&self, path: &str) -> &EntryRow {
        self.list()
            .row(&self.key(path))
            .expect("the row of this entry")
    }

    /// The first row with this title, whatever folder it is in.
    #[track_caller]
    fn first_row(&self, title: &str) -> &EntryRow {
        self.list()
            .rows()
            .find(|row| row.title == title)
            .expect("a row with this title")
    }

    /// The id of an entry by its folder and title, "Brenner GmbH/NHP 100",
    /// or by its title alone when it is in no folder.
    #[track_caller]
    fn key(&self, path: &str) -> EntryKey {
        let (folder, title) = path.rsplit_once('/').unwrap_or(("", path));
        let index = self.vm.index.as_ref().expect("an index");
        index
            .entries
            .iter()
            .find(|entry| {
                entry.title() == title
                    && (index.folders[entry.folder].own_name == folder
                        || entry.in_trash && folder == "trash")
            })
            .map(|entry| entry.key.clone())
            .expect("an entry of this path")
    }

    #[track_caller]
    fn folder(&self, name: &str) -> Place {
        let index = self.vm.index.as_ref().expect("an index");
        index
            .folders
            .iter()
            .find(|folder| folder.own_name == name)
            .map(|folder| Place::Group(folder.id.to_string()))
            .expect("a folder of this name")
    }

    fn go_to(&mut self, place: Place) {
        self.vm.go_to(place);
        self.refresh();
    }

    #[track_caller]
    fn go_to_folder(&mut self, name: &str) {
        self.go_to(self.folder(name));
    }

    fn search(&mut self, query: &str) {
        self.vm.set_query(query);
        self.refresh();
    }

    #[track_caller]
    fn pick(&mut self, path: &str) {
        let key = self.key(path);
        self.vm.pick(&key);
        self.refresh();
        assert_eq!(self.entry().key, key, "the page shows what was picked");
    }

    /// Changes the vault as an edit or a sync does.
    fn change<T>(&mut self, change: impl FnOnce(&mut VaultDocument) -> T) -> T {
        change(self.state.document_for_test())
    }

    #[track_caller]
    fn delete(&mut self, path: &str) -> EntryKey {
        let key = self.key(path);
        self.change(|document| document.delete_entry(key.as_str()))
            .expect("deleted");
        self.refresh();
        key
    }

    fn selected_title(&self) -> Option<String> {
        let key = self.vm.selected()?;
        self.vm.indexed(key).map(|entry| entry.title().to_string())
    }
}

/// Runs `test` as if the window were shown in German.
fn in_german<T>(test: impl FnOnce() -> T) -> T {
    shown_in::with(Language::German, test)
}
