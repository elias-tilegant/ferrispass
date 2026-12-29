//! The files of Apple Passwords, of Chrome and its relatives, and of Firefox.
//!
//! All of them begin with the names of their columns, in English whatever
//! language the program is in. The names of the files are translated and say
//! nothing.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDateTime};
use url::Url;
use zeroize::Zeroizing;

use crate::app::health::logins::{Place, place_of};
use crate::domain::{CustomField, as_in_a_file};
use crate::keepass::{EntryDraft, NewEntry, OneTimeKey, check_one_time_key};

use super::table::{Damaged, Row, Rows};

#[cfg(test)]
mod tests;

/// A file can have this much, about a hundred times the export of two thousand
/// passwords.
pub(super) const MAX_BYTES: usize = 20_000_000;

/// And this many rows. The main thread adds them all in one step.
const MAX_ROWS: usize = 50_000;

/// Nobody has as many entries for one website and user. An entry is compared
/// with this many of them, so one that equals a later one is added again. Nobody
/// has as many further addresses in one entry either, and the next address
/// begins another entry. Without an end, a file full of the same could keep the
/// app busy for minutes.
pub(super) const MOST_OF_ONE_LOGIN: usize = 1_000;

/// The field KeePassXC keeps another address of an entry in. The next one ends
/// in `_1`, the one after in `_2`.
pub(super) const MORE_ADDRESSES: &str = "KP2A_URL";

/// The field for a one-time code that FerrisPass cannot make, named like the
/// column it comes from. It is protected, so the page of the entry covers it.
pub(super) const OTHER_CODE: &str = "OTPAuth";

/// Nobody had a password in a browser before 1990. An earlier time is a
/// default that some program has written.
const FIRST_YEAR: i64 = 631_152_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    ApplePasswords,
    /// Chrome, Edge, Brave and Vivaldi. Nothing in the file says which.
    Chromium,
    Firefox,
}

/// What a file has to give. There is no `Debug`: the passwords are in here.
pub struct Export {
    pub layout: Layout,
    pub entries: Vec<NewEntry>,
    /// Firefox puts the keys of its own sync among the passwords. They open
    /// everything the account has, they are not a password somebody types, and
    /// they stay out, also when another program has taken them over.
    pub had_sync_keys: bool,
    /// Rows with neither a user nor a password, a note or a code.
    pub empty_rows: usize,
    /// Codes nobody can make a number from. Each is in its entry as
    /// [`OTHER_CODE`].
    pub unusable_codes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// It is gone, is a folder, or macOS does not hand it out.
    OutOfReach,
    TooLarge,
    NotText,
    Damaged(Damaged),
    /// Nothing in it belongs into a vault.
    NoPasswords,
    /// There are passwords, and columns that none of the programs writes.
    AnotherProgram,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Column {
    Title,
    Address,
    User,
    Password,
    Note,
    Code,
    Created,
    Changed,
    /// About the form or the browser and not about the login.
    Technical,
}

/// The names in small letters. Those at `true` are in every file.
fn columns(layout: Layout) -> &'static [(&'static str, Column, bool)] {
    match layout {
        Layout::ApplePasswords => &[
            ("title", Column::Title, true),
            ("url", Column::Address, true),
            ("username", Column::User, true),
            ("password", Column::Password, true),
            ("notes", Column::Note, false),
            ("otpauth", Column::Code, false),
        ],
        Layout::Chromium => &[
            ("name", Column::Title, true),
            ("url", Column::Address, true),
            ("username", Column::User, true),
            ("password", Column::Password, true),
            ("note", Column::Note, false),
        ],
        Layout::Firefox => &[
            ("url", Column::Address, true),
            ("username", Column::User, true),
            ("password", Column::Password, true),
            ("httprealm", Column::Technical, false),
            ("formactionorigin", Column::Technical, false),
            ("guid", Column::Technical, false),
            ("timecreated", Column::Created, true),
            ("timelastused", Column::Technical, false),
            ("timepasswordchanged", Column::Changed, true),
        ],
    }
}

/// `now` is the time a password cannot be younger than.
pub(super) fn read(contents: &[u8], now: NaiveDateTime) -> Result<Export, Unreadable> {
    if contents.len() > MAX_BYTES {
        return Err(Unreadable::TooLarge);
    }
    let text = std::str::from_utf8(contents).map_err(|_| Unreadable::NotText)?;
    let mut rows = Rows::of(text).map(|row| row.map_err(Unreadable::Damaged));
    let names = rows.next().ok_or(Unreadable::NoPasswords)??;
    let (layout, order) = recognise(&names)?;
    let mut export = Export {
        layout,
        entries: Vec::new(),
        had_sync_keys: false,
        empty_rows: 0,
        unusable_codes: 0,
    };
    let mut found = Vec::new();
    for (number, row) in rows.enumerate() {
        if number == MAX_ROWS {
            return Err(Unreadable::TooLarge);
        }
        let login = Login::of(row?, &order, now);
        if is_the_sync_of_firefox(&login.address) {
            export.had_sync_keys = true;
        } else if login.is_empty() {
            export.empty_rows += 1;
        } else {
            found.push(login);
        }
    }
    export.entries = put_together(found, layout)
        .into_iter()
        .map(|login| login.into_entry(&mut export.unusable_codes))
        .collect();
    if export.entries.is_empty() {
        return Err(Unreadable::NoPasswords);
    }
    Ok(export)
}

fn recognise(names: &Row) -> Result<(Layout, Vec<Column>), Unreadable> {
    // Without the names this is the first login, so it is wiped like any other.
    let names = names.values.iter();
    let names: Vec<Zeroizing<String>> = names
        .map(|name| name.trim().to_ascii_lowercase().into())
        .collect();
    let layouts = [Layout::ApplePasswords, Layout::Chromium, Layout::Firefox];
    for layout in layouts {
        let known = columns(layout);
        let column = |name: &str| known.iter().find(|(known, ..)| *known == name);
        let order: Option<Vec<Column>> = names
            .iter()
            .map(|name| column(name).map(|(_, column, _)| *column))
            .collect();
        let once = |name: &str| names.iter().filter(|it| it.as_str() == name).count() == 1;
        let is_whole = known.iter().all(|(name, _, always)| !always || once(name));
        let is_unique = names.iter().all(|name| once(name));
        if let Some(order) = order.filter(|_| is_whole && is_unique) {
            return Ok((layout, order));
        }
    }
    let is_a_password =
        |name: &Zeroizing<String>| name.contains("pass") || name.contains("kennwort");
    Err(if names.iter().any(is_a_password) {
        Unreadable::AnotherProgram
    } else {
        Unreadable::NoPasswords
    })
}

fn is_the_sync_of_firefox(address: &str) -> bool {
    after(address.trim(), "chrome://firefoxaccounts").is_some()
}

/// What comes after `begin`, in large or small letters.
fn after<'a>(address: &'a str, begin: &str) -> Option<&'a str> {
    let (first, rest) = address.split_at_checked(begin.len())?;
    first.eq_ignore_ascii_case(begin).then_some(rest)
}

#[derive(Default)]
struct Login {
    /// Empty where the program has none.
    title: String,
    address: String,
    /// The other addresses of the same login.
    more: Vec<String>,
    user: String,
    password: Zeroizing<String>,
    note: String,
    code: Zeroizing<String>,
    created: Option<NaiveDateTime>,
    changed: Option<NaiveDateTime>,
}

impl Login {
    fn of(row: Row, order: &[Column], now: NaiveDateTime) -> Self {
        let mut login = Self::default();
        for (value, column) in row.values.into_iter().zip(order) {
            // What is compared and shown is what the vault will hold.
            let text = |value: &str| as_in_a_file(value).into_owned();
            match column {
                Column::Title => login.title = text(&value),
                Column::Address => login.address = text(&value),
                Column::User => login.user = text(&value),
                Column::Password => login.password = value,
                Column::Note => login.note = text(&value),
                Column::Code => login.code = value,
                Column::Created => login.created = time(&value, now),
                Column::Changed => login.changed = time(&value, now),
                Column::Technical => {}
            }
        }
        if let Some(app) = app_of(&login.address) {
            login.address = address_of(app);
        }
        login.title = login.own_title().to_string();
        login
    }

    fn is_empty(&self) -> bool {
        self.user.trim().is_empty()
            && self.password.is_empty()
            && self.note.trim().is_empty()
            && self.code.trim().is_empty()
    }

    /// Whether `other` says the same, or less, or more, and nothing else.
    fn agrees_with(&self, other: &Self, layout: Layout) -> bool {
        let agree = |mine: &str, other: &str| mine == other || mine.is_empty() || other.is_empty();
        // Chrome makes the title out of the address. In Apple Passwords people
        // write it.
        let same_title = layout == Layout::Chromium || agree(&self.title, &other.title);
        same_title
            && *self.password == *other.password
            && agree(&self.note, &other.note)
            && agree(&self.code, &other.code)
    }

    fn take_in(&mut self, other: Self) {
        let mut addresses = std::iter::once(&self.address).chain(&self.more);
        if !other.address.is_empty() && addresses.all(|address| *address != other.address) {
            self.more.push(other.address);
        }
        if self.title.is_empty() {
            self.title = other.title;
        }
        if self.note.is_empty() {
            self.note = other.note;
        }
        if self.code.is_empty() {
            self.code = other.code;
        }
        // The password is as old as in the older one, and one that does not say
        // when it was made can be older than any other.
        self.created = self.created.min(other.created);
        let changed = [self.changed, other.changed];
        self.changed = changed.into_iter().flatten().min();
    }

    fn into_entry(self, unusable_codes: &mut usize) -> NewEntry {
        let mut draft = EntryDraft {
            title: self.title(),
            username: self.user,
            password: self.password,
            url: self.address,
            notes: self.note,
            ..EntryDraft::default()
        };
        let names = std::iter::once(MORE_ADDRESSES.to_string())
            .chain((1..).map(|number| format!("{MORE_ADDRESSES}_{number}")));
        let more = names.zip(self.more).map(|(key, value)| CustomField {
            key,
            value,
            protected: false,
        });
        draft.custom_fields = more.collect();
        match check_one_time_key(&self.code) {
            Some(OneTimeKey::Usable) => draft.otp = self.code,
            Some(OneTimeKey::IsACode | OneTimeKey::Unusable) => {
                *unusable_codes += 1;
                draft.custom_fields.push(CustomField {
                    key: OTHER_CODE.to_string(),
                    value: self.code.to_string(),
                    protected: true,
                });
            }
            None => {}
        }
        NewEntry {
            draft,
            created: self.created,
            changed: self.changed,
        }
    }

    /// Apple writes the user behind the title, as in `bank.example (nora)`.
    fn own_title(&self) -> &str {
        let title = self.title.trim();
        let user = self.user.trim();
        let without_user = title
            .strip_suffix(')')
            .and_then(|title| title.strip_suffix(user))
            .and_then(|title| title.strip_suffix(" ("))
            .filter(|title| !user.is_empty() && !title.trim().is_empty());
        without_user.unwrap_or(title).trim()
    }

    /// Firefox has no titles at all, and a list without any says nothing.
    fn title(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        let host = Url::parse(self.address.trim()).ok();
        let host = host.and_then(|url| url.host_str().map(str::to_string));
        host.filter(|host| !host.is_empty())
            .unwrap_or_else(|| self.address.trim().to_string())
    }
}

/// Milliseconds since 1970.
fn time(value: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let milliseconds: i64 = value.trim().parse().ok()?;
    // KDBX only knows whole seconds.
    let time = DateTime::from_timestamp(milliseconds.div_euclid(1000), 0)?;
    let is_likely = time.timestamp() >= FIRST_YEAR && time.naive_utc() <= now;
    is_likely.then(|| time.naive_utc())
}

/// The app of an address like `androidapp://com.example.app`, or as Chrome
/// writes it, `android://a-long-key@com.example.app/`.
fn app_of(address: &str) -> Option<&str> {
    let address = address.trim();
    let rest = after(address, "androidapp://").or_else(|| after(address, "android://"))?;
    let app = rest.rsplit('@').next()?.trim_end_matches('/');
    let is_a_name = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '.' | '_');
    (!app.is_empty() && app.chars().all(is_a_name)).then_some(app)
}

/// Where an address leads. The name of an app is no host, though it can begin
/// with a word that is only a door in front of one, like `id` or `my`.
pub(super) fn leads_to(address: &str) -> Option<Place> {
    match app_of(address) {
        Some(app) => Some(Place::Address(address_of(app))),
        None => place_of(address),
    }
}

/// As KeePass programs write it.
fn address_of(app: &str) -> String {
    format!("androidapp://{app}")
}

/// One login for all rows that lead to the same place as the same user with the
/// same password. Chrome writes one row for each address of a login.
fn put_together(found: Vec<Login>, layout: Layout) -> Vec<Login> {
    // The websites first, so that an app finds the one it belongs to.
    let (websites, apps): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|login| app_of(&login.address).is_none());
    let mut logins: Vec<Login> = Vec::with_capacity(websites.len() + apps.len());
    let one_with_room = |logins: &[Login], same: &[usize], login: &Login| {
        let mut same = same.iter().copied().take(MOST_OF_ONE_LOGIN);
        same.find(|at| {
            let other = &logins[*at];
            other.more.len() < MOST_OF_ONE_LOGIN && other.agrees_with(login, layout)
        })
    };
    let mut known: HashMap<(Place, String), Vec<usize>> = HashMap::new();
    for login in websites {
        let Some(place) = leads_to(&login.address) else {
            logins.push(login);
            continue;
        };
        let same = known.entry((place, login.user.trim().to_string()));
        let same = same.or_default();
        match one_with_room(&logins, same, &login) {
            Some(at) => logins[at].take_in(login),
            None => {
                same.push(logins.len());
                logins.push(login);
            }
        }
    }
    for app in apps {
        let user = app.user.trim().to_string();
        let name = app_of(&app.address).unwrap_or_default();
        let website = websites_of(name).find_map(|place| {
            let same = known.get(&(place, user.clone()))?;
            one_with_room(&logins, same, &app)
        });
        match website {
            Some(at) => logins[at].take_in(app),
            None => logins.push(app),
        }
    }
    logins
}

/// An app is named after the website of its maker, backwards: the ones of
/// `com.example.app` are `app.example.com` and `example.com`, the nearest first.
fn websites_of(app: &str) -> impl Iterator<Item = Place> {
    let words: Vec<&str> = app.split('.').take(4).collect();
    let lengths = (2..=words.len()).rev();
    let hosts = lengths.map(move |length| {
        let host: Vec<&str> = words[..length].iter().rev().copied().collect();
        place_of(&format!("https://{}", host.join(".")))
    });
    hosts.flatten()
}
