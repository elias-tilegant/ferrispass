//! Files that are damaged, or were changed on purpose, made at random.
//!
//! Every file is sealed again after the change, so that it gets past the
//! checksums to the code that reads it. Whatever is in it, the app may refuse
//! it, but it must not panic: in the app that is built for users a panic is
//! the end of the program, and nobody gets at the passwords any more.
//!
//! A failure names the seed of the file. `FERRISPASS_RANDOM_SEED` runs this one
//! again, and `FERRISPASS_RANDOM_CASES` says how many to run from there. A long
//! run says how far it is with `--nocapture`, and `FERRISPASS_RANDOM_THREADS`
//! leaves some of the processor to others.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Once;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Local, NaiveDate};
use keepass::db::{CustomDataItem, Entry, GroupRef};
use keepass::error::{DatabaseSaveError, LimitError};
use keepass::{Database, DatabaseKey};
use rand::{Rng as _, RngCore as _, SeedableRng as _, rngs::StdRng, seq::IndexedRandom as _};
use uuid::Uuid;

use super::merge::{
    Answers, ApplyError, Known, Open, Resolutions, Side, Thing, apply_picks, compare,
};
use super::repository::{parse_database_bytes, snapshot_from_database};
use super::{
    BroughtBack, DecodedDatabase, EditOutcome, EntryDraft, KeePassRepository, SaveAbortHandle,
    VaultDocument,
};
use crate::app::editor::{EditKind, FormField};
use crate::app::start::flow::Contents;
use crate::app::{AppState, services::copy_clock::CopyShown};
use crate::autotype::{matcher, sequence, window::ForegroundInfo};
use crate::domain::{CustomField, FaviconImage};
use crate::ui::ds::components::ThreadState;
use crate::ui::vm::after_leave::{Abilities, after_leave};
use crate::ui::vm::panel::PanelVm;
use crate::ui::vm::security::{Around, Item, SecurityPage};
pub(crate) use seal::PASSWORD;
use seal::{Dictionary, Fields, Kdbx3, Kdbx4};

mod seal;

fn key() -> DatabaseKey {
    DatabaseKey::new().with_password(PASSWORD)
}

/// Run `case` once for every seed, each on a thread of its own. The thread has
/// the seed for its name, which is what a stack that overflows says last.
pub(crate) fn for_every_seed(cases: u64, case: fn(&mut StdRng)) {
    // The threads the app opens a vault on have half a megabyte. Without
    // optimizations the same calls take about four times as much.
    const STACK_SIZE: usize = 2 * 1024 * 1024;
    let number = |name| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = number("FERRISPASS_RANDOM_SEED").unwrap_or(1);
    let cases = number("FERRISPASS_RANDOM_CASES").unwrap_or(cases);
    let threads = number("FERRISPASS_RANDOM_THREADS").unwrap_or(4);
    let test = std::thread::current();
    let test = test.name().unwrap_or_default();
    let next = std::sync::atomic::AtomicU64::new(first);
    let slowest = std::sync::Mutex::new((Duration::ZERO, 0));
    let work = || {
        loop {
            let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if seed >= first + cases {
                break;
            }
            let done = seed - first;
            if done > 0 && done.is_multiple_of(5_000) {
                println!("{test}: {done} of {cases} files");
            }
            let start = Instant::now();
            let thread = std::thread::Builder::new()
                .name(format!("FERRISPASS_RANDOM_SEED={seed}"))
                .stack_size(STACK_SIZE)
                .spawn(move || case(&mut StdRng::seed_from_u64(seed)));
            let ended_well = thread.expect("a thread").join().is_ok();
            if !ended_well {
                // The other threads need not go on.
                next.store(first + cases, std::sync::atomic::Ordering::Relaxed);
                panic!("FERRISPASS_RANDOM_SEED={seed} panicked");
            }
            let mut slowest = slowest.lock().expect("no case panicked");
            *slowest = (*slowest).max((start.elapsed(), seed));
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(work);
        }
    });
    let (time, seed) = slowest.into_inner().expect("no case panicked");
    println!("{cases} files from {first} on, the slowest is {seed} with {time:?}");
}

/// A vault with something of everything the app reads.
fn vault() -> Element {
    let icons: String = icons()
        .iter()
        .enumerate()
        .map(|(number, icon)| {
            let (id, data) = (id(0x40 + number as u128), STANDARD.encode(icon));
            format!(
                "<Icon><UUID>{id}</UUID><Data>{data}</Data><Name>Icon</Name>\
                 <LastModificationTime>{TIME}</LastModificationTime></Icon>"
            )
        })
        .collect();
    let times = |day: u8| {
        let time = STANDARD.encode((63_900_000_000_i64 + 86_400 * i64::from(day)).to_le_bytes());
        format!(
            "<Times><CreationTime>{TIME}</CreationTime>\
             <LastModificationTime>{time}</LastModificationTime>\
             <LastAccessTime>{TIME}</LastAccessTime><ExpiryTime>{TIME}</ExpiryTime>\
             <Expires>True</Expires><UsageCount>3</UsageCount>\
             <LocationChanged>{TIME}</LocationChanged></Times>"
        )
    };
    let string =
        |key: &str, value: &str| format!("<String><Key>{key}</Key><Value>{value}</Value></String>");
    let secret = |key: &str, value: &str| {
        let value = STANDARD.encode(value);
        format!("<String><Key>{key}</Key><Value Protected=\"True\">{value}</Value></String>")
    };
    let entry = |number: u128, title: &str, day: u8, strings: &str, history: &str| {
        format!(
            "<Entry><UUID>{}</UUID><IconID>{number}</IconID><CustomIconUUID>{}</CustomIconUUID>\
             <ForegroundColor>#FF0000</ForegroundColor><BackgroundColor>#00FF00</BackgroundColor>\
             <OverrideURL>cmd://{title}</OverrideURL><Tags>Work;Favorite,{title}</Tags>{}{}{}{}{}{}\
             {strings}\
             <Binary><Key>a.txt</Key><Value Ref=\"0\"/></Binary>\
             <AutoType><Enabled>True</Enabled>\
             <DataTransferObfuscation>0</DataTransferObfuscation>\
             <DefaultSequence>{{USERNAME}}{{TAB}}{{PASSWORD}}{{DELAY 100}}</DefaultSequence>\
             <Association><Window>*{title}*</Window><KeystrokeSequence/></Association></AutoType>\
             <CustomData><Item><Key>plugin</Key><Value>1</Value>\
             <LastModificationTime>{TIME}</LastModificationTime></Item></CustomData>\
             <PreviousParentGroup>{}</PreviousParentGroup>{history}</Entry>",
            id(number),
            id(0x40 + number % 7),
            times(day),
            string("Title", title),
            string("UserName", "somebody"),
            secret("Password", "correct horse"),
            string("URL", "https://example.com/login?a=b"),
            string("Notes", "First line\nSecond line"),
            id(0x20),
        )
    };
    let group = |number: u128, name: &str, children: &str| {
        format!(
            "<Group><UUID>{}</UUID><Name>{name}</Name><Notes>Notes</Notes><IconID>48</IconID>\
             <CustomIconUUID>{}</CustomIconUUID>{}<IsExpanded>True</IsExpanded>\
             <DefaultAutoTypeSequence>{{PASSWORD}}{{ENTER}}</DefaultAutoTypeSequence>\
             <EnableAutoType>null</EnableAutoType><EnableSearching>True</EnableSearching>\
             <LastTopVisibleEntry>{}</LastTopVisibleEntry>\
             <PreviousParentGroup>{}</PreviousParentGroup><Tags>One;Two</Tags>{children}</Group>",
            id(number),
            id(0x40),
            times(1),
            id(1),
            id(0x20),
        )
    };
    let history = format!(
        "<History>{}{}{}</History>",
        entry(1, "Before", 1, "", ""),
        entry(1, "Later", 2, "", ""),
        entry(1, "Last", 3, "", "")
    );
    let code = "otpauth://totp/Example:somebody?secret=JBSWY3DPEHPK3PXP&amp;period=30&amp;digits=6\
                &amp;algorithm=SHA1&amp;issuer=Example";
    let sap = [
        ("SAP_HOST", "sap.example.com"),
        ("SAP_INSTANCE", "0"),
        ("SAP_CLIENT", "100"),
        ("SAP_LANG", "EN"),
    ]
    .map(|(key, value)| string(key, value))
    .concat();
    let below = group(
        0x22,
        "Below",
        &entry(3, "SAP", 5, &(sap + &string("otp", code)), ""),
    );
    let children = [
        entry(1, "Mail", 4, "", &history),
        entry(2, "Code", 4, &secret("otp", "JBSW Y3DP EHPK 3PXP"), ""),
        group(0x21, "Work", &(entry(4, "Bank", 5, "", &history) + &below)),
        group(0x20, "Recycle Bin", &entry(5, "Old", 5, "", "")),
    ];
    let meta = format!(
        "<Generator>KeePass</Generator><DatabaseName>Vault</DatabaseName>\
         <DatabaseNameChanged>{TIME}</DatabaseNameChanged>\
         <DatabaseDescription>For tests</DatabaseDescription>\
         <DatabaseDescriptionChanged>{TIME}</DatabaseDescriptionChanged>\
         <DefaultUserName>somebody</DefaultUserName>\
         <DefaultUserNameChanged>{TIME}</DefaultUserNameChanged>\
         <MaintenanceHistoryDays>365</MaintenanceHistoryDays><Color>#112233</Color>\
         <MasterKeyChanged>{TIME}</MasterKeyChanged><MasterKeyChangeRec>-1</MasterKeyChangeRec>\
         <MasterKeyChangeForce>-1</MasterKeyChangeForce>\
         <MemoryProtection><ProtectTitle>False</ProtectTitle><ProtectUserName>False</ProtectUserName>\
         <ProtectPassword>True</ProtectPassword><ProtectURL>False</ProtectURL>\
         <ProtectNotes>False</ProtectNotes></MemoryProtection><CustomIcons>{icons}</CustomIcons>\
         <RecycleBinEnabled>True</RecycleBinEnabled><RecycleBinUUID>{}</RecycleBinUUID>\
         <RecycleBinChanged>{TIME}</RecycleBinChanged>\
         <EntryTemplatesGroup>{}</EntryTemplatesGroup>\
         <EntryTemplatesGroupChanged>{TIME}</EntryTemplatesGroupChanged>\
         <HistoryMaxItems>10</HistoryMaxItems><HistoryMaxSize>6291456</HistoryMaxSize>\
         <SettingsChanged>{TIME}</SettingsChanged>\
         <CustomData><Item><Key>plugin</Key><Value>1</Value></Item></CustomData>",
        id(0x20),
        id(0),
    );
    let deleted = format!(
        "<DeletedObjects><DeletedObject><UUID>{}</UUID><DeletionTime>{TIME}</DeletionTime>\
         </DeletedObject><DeletedObject><UUID>{}</UUID><DeletionTime>{TIME}</DeletionTime>\
         </DeletedObject></DeletedObjects>",
        id(6),
        id(0x23)
    );
    Element::read(&format!(
        "<KeePassFile><Meta>{meta}</Meta><Root>{}{deleted}</Root></KeePassFile>",
        group(0x10, "Root", &children.concat())
    ))
}

/// A vault in which a color is `text` instead, which is no color.
pub(crate) fn file_with_an_unreadable_color(text: &str) -> Vec<u8> {
    let mut vault = vault();
    vault.first("BackgroundColor").children[0].text = text.into();
    vault.seal(false, false)
}

/// This XML as a file.
pub(crate) fn file_with_xml(xml: String) -> Vec<u8> {
    let file = Kdbx4::new(xml.into_bytes());
    file.seal(&file.header(), &file.payload())
}

const TIME: &str = "gMzi4A4AAAA=";

fn id(number: u128) -> String {
    STANDARD.encode(number.to_be_bytes())
}

/// An element of the XML, or a text where the name is empty.
#[derive(Clone, Default)]
struct Element {
    name: String,
    attributes: String,
    text: String,
    children: Vec<Element>,
}

impl Element {
    /// Read the XML of [`vault`], which has no comments and the like.
    fn read(xml: &str) -> Self {
        let mut open = vec![Element::default()];
        for part in xml.split('<').skip(1) {
            let (tag, text) = part.split_once('>').expect("a whole tag");
            if tag.starts_with('/') {
                let element = open.pop().expect("an open element");
                open.last_mut().expect("a parent").children.push(element);
            } else {
                let empty = tag.ends_with('/');
                let tag = tag.trim_end_matches('/');
                let (name, attributes) = tag.split_once(' ').unwrap_or((tag, ""));
                let element = Element {
                    name: name.into(),
                    attributes: attributes.into(),
                    ..Element::default()
                };
                if empty {
                    open.last_mut().expect("a parent").children.push(element);
                } else {
                    open.push(element);
                }
            }
            if !text.is_empty() {
                let text = Element {
                    text: text.into(),
                    ..Element::default()
                };
                open.last_mut().expect("a parent").children.push(text);
            }
        }
        open.remove(0).children.remove(0)
    }

    fn write(&self, xml: &mut String) {
        if self.name.is_empty() {
            xml.push_str(&self.text);
            return;
        }
        let Element {
            name, attributes, ..
        } = self;
        xml.push_str(&format!("<{name} {attributes}>"));
        self.children.iter().for_each(|child| child.write(xml));
        xml.push_str(&format!("</{name}>"));
    }

    /// The first element with this name.
    fn first(&mut self, name: &str) -> &mut Element {
        let place = (0..self.count())
            .find(|place| self.at(*place).is_some_and(|element| element.name == name));
        self.at(place.expect("one is there")).expect("this one")
    }

    /// Encrypt the protected values, in the order of the document. What is not
    /// Base64 stays as it is, and is an error either way. Blanks and comments
    /// in it do not count.
    fn encrypt(&mut self, cipher: &mut seal::ValueCipher) {
        if self.name.is_empty() {
            return;
        }
        let only_text = self.children.iter().all(|child| child.name.is_empty());
        if only_text && self.attributes == "Protected=\"True\"" {
            let text: String = self.children.iter().map(|child| &*child.text).collect();
            let text = text.replace("<!-- a -->", "");
            let text: String = text.split_ascii_whitespace().collect();
            if let Ok(value) = STANDARD.decode(text) {
                self.children = vec![Element {
                    text: STANDARD.encode(cipher.encrypt(&value)),
                    ..Element::default()
                }];
            }
        }
        for child in &mut self.children {
            child.encrypt(cipher);
        }
    }

    /// Seal this as the XML of a file, with its protected values encrypted or
    /// as they are.
    fn seal(mut self, is_kdbx3: bool, is_encrypted: bool) -> Vec<u8> {
        if is_encrypted {
            self.encrypt(&mut seal::ValueCipher::new());
        }
        let mut xml = String::new();
        self.write(&mut xml);
        if is_kdbx3 {
            let mut file = Kdbx3::new(xml.into_bytes());
            if is_encrypted {
                file = file.with_encrypted_values();
            }
            return file.seal(&file.payload());
        }
        let mut file = Kdbx4::new(xml.into_bytes());
        if is_encrypted {
            file = file.with_encrypted_values();
        }
        file.seal(&file.header(), &file.payload())
    }

    fn count(&self) -> usize {
        1 + self.children.iter().map(Element::count).sum::<usize>()
    }

    /// The element at this place, counted from the start of the document.
    fn at(&mut self, mut place: usize) -> Option<&mut Element> {
        if place == 0 {
            return Some(self);
        }
        place -= 1;
        for child in &mut self.children {
            let count = child.count();
            if place < count {
                return child.at(place);
            }
            place -= count;
        }
        None
    }

    fn any(&mut self, rng: &mut StdRng) -> &mut Element {
        let place = rng.random_range(0..self.count());
        self.at(place).expect("a place in the document")
    }

    /// Change something somewhere.
    fn change(&mut self, rng: &mut StdRng) {
        let other = self.any(rng).clone();
        // Not so often, because it makes the file large.
        let many = *[2, 2, 2, 2, 20, 120, 1000].choose(rng).expect("a number");
        let place = self.any(rng);
        match rng.random_range(0..12) {
            0 => *place = Element::default(),
            1 => *place = other,
            2 => place.children.push(other),
            3 => place.children.insert(0, other),
            4 => place.children.clear(),
            5 => {
                let at = rng.random_range(0..=place.children.len());
                place.children.truncate(at);
            }
            6 if place.count() * many < 20_000 => {
                let copies = vec![place.clone(); many];
                place.children.extend(copies);
            }
            7 => {
                // Still a whole group or entry, but for the ones in it.
                let mut outside = place.clone();
                let inside = ["Group", "Entry", "History"];
                let is_outside = |child: &Element| !inside.contains(&child.name.as_str());
                outside.children.retain(is_outside);
                for _ in 0..many {
                    let inside = std::mem::replace(place, outside.clone());
                    place.children.push(inside);
                }
            }
            8 => place.name = other.name,
            9 => {
                place.attributes = [
                    "Protected=\"True\"",
                    "Protected=\"\"",
                    "Protected=\"1\" Protected=\"2\"",
                    "Ref=\"1\"",
                    "Ref=\"18446744073709551615\"",
                    "Ref=\"-1\"",
                    "Compressed=\"True\" ID=\"0\"",
                ]
                .choose(rng)
                .expect("an attribute")
                .to_string();
            }
            _ => {
                let text = odd_text(rng);
                place.text = text.clone();
                place.children = vec![Element {
                    text,
                    ..Element::default()
                }];
            }
        }
    }
}

/// A text no field of a vault expects.
fn odd_text(rng: &mut StdRng) -> String {
    let texts = [
        "",
        " ",
        "0",
        "-1",
        "1",
        "null",
        "True",
        "1e999",
        "NaN",
        "9223372036854775807",
        "-9223372036854775808",
        "18446744073709551615",
        "99999999999999999999999999",
        "2026-12-24T18:00:00Z",
        "0000-00-00T00:00:00Z",
        "9999-12-31T23:59:59Z",
        "+262142-12-31T23:59:59Z",
        "-262143-01-01T00:00:00-23:59",
        "2026-12-24T18:00:00+99:99",
        "#FF000",
        "#ÄÖÜ",
        "İstanbul ẞ ﷽",
        "e\u{301}\u{202e}\u{feff}👩‍👩‍👧",
        "&#0;",
        "&#x10FFFF;",
        "&unknown;",
        "&lt;Group&gt;",
        "<![CDATA[a,b]]>",
        "<!-- a -->",
        ",;,;,;,;",
        "*?*?*?*?*?*?*?*",
        "{DELAY 99999999999999999999}{TAB 4294967296}{",
        "{REF:P@I:00000000000000000000000000000000}",
        "otpauth://totp/a?secret=AAAA&amp;period=0",
        "otpauth://totp/a?secret=AAAA&amp;period=18446744073709551615&amp;digits=4294967295",
        "otpauth://totp/a?secret=&amp;digits=0&amp;algorithm=SHA512",
        "otpauth://hotp/%FF%00?secret=A",
        "http://[::1",
        "one\u{b}two\u{c}three\u{1}\u{1b}\u{fffe}\u{ffff}",
        "https://ex ample.com:99999/%",
        "SAP_HOST",
        "Title",
        "otp",
    ];
    match rng.random_range(0..8) {
        // A time or an id, or a few bytes more or less than one.
        0 | 1 => {
            let mut bytes = vec![0; rng.random_range(0..20)];
            rng.fill_bytes(&mut bytes);
            STANDARD.encode(bytes)
        }
        2 => {
            let seconds = [i64::MIN, -1, 0, 1, 315_537_897_599, i64::MAX];
            STANDARD.encode(seconds.choose(rng).expect("a time").to_le_bytes())
        }
        3 => id(rng.random_range(0..0x50)),
        4 => {
            let letter = ["a", "ä", " ", "\n", "9", "/", "👩"].choose(rng);
            letter.expect("a letter").repeat(rng.random_range(1..3_000))
        }
        _ => texts.choose(rng).expect("a text").to_string(),
    }
}

/// Change some bytes, take some out or put some in.
fn change_bytes(bytes: &mut Vec<u8>, rng: &mut StdRng) {
    let at = rng.random_range(0..=bytes.len());
    let end = (at + rng.random_range(0..40)).min(bytes.len());
    match rng.random_range(0..6) {
        0 => bytes.truncate(at),
        1 => drop(bytes.drain(at..end)),
        2 => {
            let copy = bytes[at..end].to_vec();
            bytes.splice(at..at, copy);
        }
        3 => rng.fill_bytes(&mut bytes[at..end]),
        4 => bytes[at..end].fill(*[0, 0xff].choose(rng).expect("a byte")),
        _ => {
            if let Some(byte) = bytes.get_mut(at) {
                *byte ^= 1 << rng.random_range(0..8);
            }
        }
    }
}

/// Now and then, so that most files have one or two changes and still open.
fn sometimes(rng: &mut StdRng) -> bool {
    rng.random_range(0..8) == 0
}

/// Change the fields of a header.
fn change_fields(fields: &mut Fields, rng: &mut StdRng) {
    let at = rng.random_range(0..fields.len());
    match rng.random_range(0..6) {
        0 => drop(fields.remove(at)),
        1 => fields.push(fields[at].clone()),
        2 => fields[at].0 = rng.random(),
        3 => fields[at].1.clear(),
        _ => change_bytes(&mut fields[at].1, rng),
    }
}

/// Change how the key is derived, but never to something that takes long: the
/// app asks before that, and some files would take minutes here.
fn change_key_derivation(parameters: &mut Dictionary, rng: &mut StdRng) {
    let sizes = |rng: &mut StdRng| {
        let sizes = [0_u64, 1, 2, 8 * 1024, 64 * 1024, u64::MAX];
        sizes.choose(rng).expect("a size").to_le_bytes().to_vec()
    };
    if rng.random() {
        *parameters = seal::argon2(&sizes(rng), &sizes(rng), &sizes(rng)[..4]);
    }
    let at = rng.random_range(0..parameters.len());
    match rng.random_range(0..6) {
        0 => drop(parameters.remove(at)),
        1 => parameters.push(parameters[at].clone()),
        2 => parameters[at].0 = rng.random(),
        3 => parameters[at].2.clear(),
        4 => drop(parameters[at].2.pop()),
        _ => {
            let size = sizes(rng);
            for (_, name, value) in parameters {
                if name == "R" {
                    *value = size.clone();
                }
            }
        }
    }
}

/// A time of [`vault`], or one no calendar has.
fn any_time(rng: &mut StdRng) -> i64 {
    let odd = [i64::MIN, -1, 0, 1, 253_402_300_799, i64::MAX];
    match rng.random_range(0..6) {
        0 => *odd.choose(rng).expect("a time"),
        // In the days its versions were made.
        _ => 1_764_403_200 + 86_400 * rng.random_range(0..7) + rng.random_range(0..2),
    }
}

/// What this app writes down about answers and deletions, as somebody else
/// makes it up.
fn invent_markers(vault: &mut Element, rng: &mut StdRng) {
    let names = [
        "took",
        "against",
        "folder-took",
        "folder-against",
        "kept",
        "gone",
        "version",
        "moved",
        "knew",
        "places",
        "answers",
        "trash",
        "with-folder",
        "?",
    ];
    for _ in 0..rng.random_range(1..4) {
        let mut places = Vec::new();
        for place in 0..vault.count() {
            if vault.at(place).is_some_and(|it| it.name == "CustomData") {
                places.push(place);
            }
        }
        let place = *places.choose(rng).expect("plugin data");
        let many = *[1, 3, 300].choose(rng).expect("a number");
        let words = *[1, 4, 2_000 / many].choose(rng).expect("a number");
        for _ in 0..many {
            let about = Uuid::from_u128(rng.random_range(0..0x25));
            let kind = match rng.random_range(0..3) {
                0 => "Answer".to_string(),
                1 => "Stayed".to_string(),
                _ => format!("Deleted.{about}"),
            };
            let mut text = String::new();
            for _ in 0..words {
                let name = names.choose(rng).expect("a name");
                text += &format!("{name} {} ", any_time(rng));
            }
            let key = format!("FerrisPass.{kind}.{}", any_time(rng));
            let item = format!("<Item><Key>{key}</Key><Value>{text}</Value></Item>");
            let data = vault.at(place).expect("the plugin data");
            data.children.push(Element::read(&item));
        }
    }
}

/// A file with a few changes anywhere in it.
fn any_file(rng: &mut StdRng) -> Vec<u8> {
    let mut tree = vault();
    if sometimes(rng) {
        invent_markers(&mut tree, rng);
    }
    for _ in 0..rng.random_range(0..4) {
        tree.change(rng);
    }
    let mut xml = String::new();
    tree.write(&mut xml);
    let mut xml = xml.into_bytes();
    if sometimes(rng) {
        change_bytes(&mut xml, rng);
    }

    if rng.random_range(0..4) == 0 {
        let mut file = Kdbx3::new(xml);
        if sometimes(rng) {
            change_fields(&mut file.header, rng);
        }
        let mut payload = file.payload();
        if sometimes(rng) {
            change_bytes(&mut payload, rng);
        }
        return file.seal(&payload);
    }

    let mut file = Kdbx4::new(xml);
    if sometimes(rng) {
        change_fields(&mut file.inner_header, rng);
    }
    if sometimes(rng) {
        change_key_derivation(&mut file.key_derivation, rng);
    }
    let mut header = file.header();
    if sometimes(rng) {
        change_fields(&mut header, rng);
    }
    let mut payload = file.payload();
    if sometimes(rng) {
        change_bytes(&mut payload, rng);
    }
    let mut sealed = file.seal(&header, &payload);
    if sometimes(rng) {
        change_bytes(&mut sealed, rng);
    }
    sealed
}

/// The first of some files that opens.
pub(crate) fn any_open_vault(rng: &mut StdRng) -> VaultDocument {
    loop {
        if let Ok(document) = KeePassRepository::open_bytes(&any_file(rng), PASSWORD, None) {
            return document;
        }
    }
}

/// What the app does with a vault, short of showing it.
fn use_vault(document: &mut VaultDocument, rng: &mut StdRng) {
    let snapshot = document.snapshot_rc();
    for query in ["mail", "a", "exmaple com", "ä"] {
        crate::app::search::ranked_entries(&snapshot, query);
        crate::app::search::match_groups(&snapshot.root, None, query);
    }
    let _ = snapshot.entries_with_otp();
    let foreground = ForegroundInfo {
        pid: 0,
        app_name: "Mail".into(),
        window_title: "Mail - example.com".into(),
        browser: false,
    };
    matcher::rank(&snapshot, &foreground);
    matcher::held_back_in_browser(&snapshot, &foreground);
    for entry in snapshot.entries_recursive().into_iter().take(50) {
        let _ = document.totp_for_entry(&entry.id);
        let _ = document.password_for_entry(&entry.id);
        let _ = crate::launch::primary_launcher_for(entry);
        for field in &entry.custom_fields {
            let _ = sequence::parse(&field.value);
        }
        if let Some(icon) = &entry.favicon.image {
            draw(icon);
        }
        let versions = document.versions(&entry.id, 100);
        for version in versions.expect("an entry of the vault").list {
            let whole = document.version(&entry.id, version.number);
            whole.expect("a version of the list");
        }
    }

    let entries: Vec<String> = snapshot
        .entries_recursive()
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    let groups: Vec<String> = document
        .database()
        .iter_all_groups()
        .map(|group| group.id().to_string())
        .collect();
    let group = groups.choose(rng).expect("the first group");
    if let Some(entry) = entries.choose(rng) {
        let _ = match rng.random_range(0..8) {
            0 => document.toggle_starred(entry).map(drop),
            7 => {
                bring_a_version_back(document, entry, rng);
                Ok(())
            }
            5 => {
                let copy = document.save_a_copy(entry, " copy").map(drop);
                // Until the file has it, only a merge that knows of it may come.
                document.note_in_file(document.generation());
                copy
            }
            1 => document.move_entry(entry, group),
            2 => document.delete_entry(entry),
            3 => document.delete_entry_permanent(entry),
            4 => document.restore_entry(entry),
            _ => {
                edit_an_entry(document, entry, rng);
                Ok(())
            }
        };
    }
    let other = groups.choose(rng).expect("the first group");
    let _ = match rng.random_range(0..4) {
        0 => document.move_group(group, other),
        1 => document.delete_group(group),
        2 => document.restore_group(group),
        _ => document.create_group(group, "New").map(drop),
    };
}

/// Bring one of the earlier versions of an entry back, if it has any.
fn bring_a_version_back(document: &mut VaultDocument, entry: &str, rng: &mut StdRng) {
    let versions = document.versions(entry, 0).expect("an entry of the vault");
    if versions.count == 0 {
        return;
    }
    let number = rng.random_range(0..versions.count);
    let came = document.bring_back(entry, number, versions.seen, rng.random());
    let came = came.expect("an entry of the vault");
    assert_ne!(came, BroughtBack::Changed, "nothing has changed it");
}

/// Save an edit of an entry that was changed elsewhere since the editor opened.
fn edit_an_entry(document: &mut VaultDocument, entry: &str, rng: &mut StdRng) {
    let mut opened = document.open_entry(entry).expect("an entry of the vault");
    let _ = opened.is_too_much_to_edit();
    let mine = changed(opened.fields(), rng);
    let _ = document.change_entry(entry, |theirs| *theirs = changed(theirs, rng));
    if let Ok(EditOutcome::Ask(questions)) = document.save_edit(&opened, &mine, None, None) {
        for question in &questions {
            opened.answered(question, rng.random());
        }
        let outcome = document.save_edit(&opened, &mine, None, None);
        let outcome = outcome.expect("only the answers were missing");
        assert!(matches!(outcome, EditOutcome::Done(_)), "asked twice");
    }
}

const IN_AN_ADDRESS: &str = "geheim-in-an-address";

/// An address nobody may see the whole of, with something in front of it that
/// shows nothing.
fn address_with_a_password(rng: &mut StdRng) -> String {
    let mut pick = |from: &[&str]| from.choose(rng).expect("one of them").to_string();
    let space = pick(&["", " ", "\t", "\u{a0}", " \t\u{a0} "]);
    let scheme = pick(&["", "//", "https://", "smb://", "vnc://", "smb://a:b@CORP\\"]);
    let slash = pick(&["", "", "/x"]);
    let far = [1, 1, 1, 3_330, 10_000].choose(rng).expect("one of them");
    let long = [1, 1, 1, 900].choose(rng).expect("one of them");
    let password = IN_AN_ADDRESS.repeat(*long);
    format!(
        "{}{scheme}ida:{password}{slash}@mail.example/a",
        space.repeat(*far)
    )
}

fn changed(draft: &EntryDraft, rng: &mut StdRng) -> EntryDraft {
    let mut draft = draft.clone();
    for _ in 0..rng.random_range(0..4) {
        let text = odd_text(rng);
        match rng.random_range(0..9) {
            0 => draft.title = text,
            1 => draft.username = text,
            2 => draft.password = text.into(),
            3 if rng.random() => draft.url = address_with_a_password(rng),
            3 => draft.url = text,
            4 => draft.notes = text,
            5 => draft.otp = text.into(),
            // A comma or a semicolon ends a tag in the file.
            6 => draft.tags = vec![text.replace([',', ';'], " "), "Work".into()],
            7 => drop(draft.custom_fields.pop()),
            _ => draft.custom_fields.push(CustomField {
                key: odd_text(rng),
                value: text,
                protected: rng.random(),
            }),
        }
    }
    draft
}

/// What the windows make of a vault: quick access, the page "Security" and the
/// one about somebody who leaves.
fn show(database: &Database) {
    let path = Path::new("/nowhere/changed-at-random.kdbx");
    let mut state = AppState::default();
    let vault = state.open_in_front_for_test(path, database.clone());
    static IS_SHARED: Once = Once::new();
    IS_SHARED.call_once(|| {
        AppState::share_for_test(path);
        let day = NaiveDate::from_ymd_opt(2026, 1, 1);
        state
            .keep_last_day(vault, day)
            .expect("it stays on this Mac");
    });

    let mut panel = PanelVm::default();
    for query in ["", "mail", "a", "exmaple com", "ä", "abc 100"] {
        panel.set_query(query, &state);
        for hit in panel.results() {
            for text in [&hit.title, &hit.user, &hit.address] {
                assert!(text.len() < 1_100, "a line of {} bytes", text.len());
                assert!(!text.contains(&IN_AN_ADDRESS[..6]), "a password: {text}");
            }
        }
        for _ in 0..panel.results().len().min(20) {
            panel.preview();
            panel.main_action();
            panel.bar(CopyShown {
                held: false,
                thread: ThreadState::Idle,
            });
            panel.move_selection(1);
        }
    }

    let around = Around {
        now: Local::now(),
        sap_gui: true,
        typing: true,
    };
    let mut page = SecurityPage::default();
    page.refresh(&state, &around);
    state.estimate_for_test(usize::MAX);
    page.show_hidden();
    page.refresh(&state, &around);
    let vm = page.vm().expect("a vault is open").clone();
    for item in vm.items.iter().take(20) {
        let Item::Entry(row) = item else { continue };
        assert!(
            row.title.len() < 1_100,
            "a line of {} bytes",
            row.title.len()
        );
        page.select(Some(row.key.clone()));
        page.refresh(&state, &around);
    }
    let left = after_leave(&state, vault, Abilities::default(), around.now);
    assert!(left.is_some(), "a page for a shared vault");

    let snapshot = state.open_vault().expect("open").snapshot().clone();
    let contents = Contents::of(&snapshot);
    assert!(contents.sap_systems + contents.remote <= contents.entries);
    for entry in snapshot.entries_recursive().into_iter().take(20) {
        show_in_the_editor(&state, &entry.id);
    }
}

/// What the editor asks about an entry before anybody has typed a letter.
fn show_in_the_editor(state: &AppState, entry: &str) {
    let Some(mut editor) = state.open_editor(entry) else {
        return;
    };
    assert!(editor.changes().is_empty(), "nobody changed anything");
    for kind in EditKind::ALL {
        editor.set_kind(kind);
        for slot in editor.lines().iter().flatten() {
            editor.text(slot.field.clone());
            editor.proposed(&slot.field);
            if let FormField::Entry(field) = &slot.field {
                editor.wrong(field);
                editor.remark(field);
            }
        }
        editor.additions();
        editor.changes();
        editor.sign_in_line();
        editor.unready();
        editor.valid_until();
    }
    for query in ["", "a"] {
        let folders = state.folders_for_editor(&editor, query);
        for folder in folders.expect("the vault is open").folders {
            assert!(folder.inside.len() < 1_100, "a line of many bytes");
        }
    }
}

/// All that can be read in a vault, sorted: the library does not keep the order
/// of the entries in a group.
fn texts(database: &Database) -> String {
    texts_of_data(&database.meta.custom_data) + &texts_of_group(&database.root())
}

fn sorted(texts: impl Iterator<Item = String>) -> String {
    let mut texts: Vec<String> = texts.collect();
    texts.sort();
    texts.concat()
}

fn texts_of_group(group: &GroupRef<'_>) -> String {
    let entries = group.entries().map(|entry| texts_of_entry(&entry));
    let groups = group.groups().map(|group| texts_of_group(&group));
    let own = format!("Group {} with {:?}\n", group.name, group.notes);
    own + &texts_of_data(&group.custom_data) + &sorted(entries) + &sorted(groups)
}

fn texts_of_entry(entry: &Entry) -> String {
    let fields = entry.fields.iter();
    // One that is empty is the same as none.
    let fields = fields.filter(|(_, value)| !value.get().trim().is_empty());
    let fields = fields.map(|(key, value)| {
        let value = (value.get(), value.is_protected());
        format!("{key} = {value:?}\n")
    });
    let history = entry.history.iter();
    let history = history.flat_map(|history| history.get_entries().iter().map(texts_of_entry));
    let own = format!("Entry with {:?}\n", entry.tags);
    own + &sorted(fields) + &texts_of_data(&entry.custom_data) + &history.collect::<String>()
}

fn texts_of_data(data: &HashMap<String, CustomDataItem>) -> String {
    sorted(
        data.iter()
            .map(|(key, item)| format!("{key} = {:?}\n", item.value)),
    )
}

fn assert_same(one: &Database, other: &Database) {
    let [one, other] = [one, other].map(texts);
    // Only the first difference: there can be a lot of text.
    let difference = one
        .lines()
        .zip(other.lines())
        .find(|(one, other)| one != other);
    assert_eq!(difference, None);
    assert_eq!(one.len(), other.len());
}

/// Save a vault if it can be saved. Then it opens again and has lost nothing.
fn save(database: &Database) {
    let mut file = Vec::new();
    let saved = database.save(&mut file, key());
    let too_deep = matches!(saved, Err(DatabaseSaveError::Limit(LimitError::TooDeep)));
    assert!(!too_deep, "it opened, so nothing in it was too deep");
    if saved.is_ok() {
        let read = parse_database_bytes(&file, key()).expect("what was saved opens");
        assert_eq!(read.num_entries(), database.num_entries());
        assert_eq!(read.num_groups(), database.num_groups());
        assert_same(&read, database);
    }
}

fn open_use_merge_and_save(rng: &mut StdRng) {
    let mut original = String::new();
    vault().write(&mut original);
    let original = file_with_xml(original);
    let mut original =
        KeePassRepository::open_bytes(&original, PASSWORD, None).expect("the unchanged vault");

    let file = any_file(rng);
    let Ok(mut document) = KeePassRepository::open_bytes(&file, PASSWORD, None) else {
        return;
    };
    save(document.database());
    merge(document.database(), original.database(), rng);
    use_vault(&mut document, rng);
    show(document.database());
    save(document.database());

    // The same file, written by another program over the one of an open vault.
    use_vault(&mut original, rng);
    let abort = SaveAbortHandle::new();
    let icons = original.known_icons();
    let Ok(changed) = VaultDocument::open_changed_file(&file, key(), icons, &abort) else {
        return;
    };
    if let Some(mut merged) = merge(original.database(), changed.database(), rng) {
        merged.config = changed.database().config.clone();
        save(&merged);
        let icons = original.known_icons_with(&changed);
        let merged = DecodedDatabase::with_abort(merged, icons, &abort);
        original.replace_database(merged.expect("nobody stops it"));
        use_vault(&mut original, rng);
        show(original.database());
        save(original.database());
    }
}

/// Merge two vaults, with any answers to the questions.
fn merge(ours: &Database, theirs: &Database, rng: &mut StdRng) -> Option<Database> {
    let mut known = Known::default();
    if rng.random() {
        let together = DateTime::from_timestamp(any_time(rng), 0);
        let open = Open {
            content: rng.random(),
            place: rng.random(),
            deletion: rng.random(),
        };
        let about = Uuid::from_u128(rng.random_range(0..0x25));
        let open = [Thing::Entry(about), Thing::Folder(about)].map(|thing| (thing, open));
        known = Known::new(together.map(|time| time.naive_utc()), open);
    }
    let is_one_answered = rng.random();
    let mut side = || {
        if rng.random() {
            Side::Local
        } else {
            Side::Remote
        }
    };
    if is_one_answered {
        // Some answers wait, and by now each side holds what the other one had.
        let before = compare(theirs, ours, &known);
        let mut answers = Answers::default();
        for question in before.questions() {
            answers.give(question.thing.clone(), side());
            if side() == Side::Local {
                answers.take_back(&question.thing);
            }
        }
        known.keep(&before, &answers);
    }
    let report = compare(ours, theirs, &known);
    let mut picks = Resolutions::default();
    let mut rows = Vec::new();
    for conflict in &report.conflicts {
        picks.entries.insert(conflict.id.clone(), side());
        rows.extend(&conflict.fields);
    }
    for conflict in &report.group_conflicts {
        picks.groups.insert(conflict.id.clone(), side());
        rows.extend(&conflict.fields);
    }
    picks.metadata = Some(side());
    rows.extend(report.metadata_conflict.iter().flat_map(|it| &it.fields));
    for row in rows {
        assert!(!row.label.shown().is_empty(), "a question without a name");
    }
    let merged = apply_picks(ours, theirs, &picks, &report);
    let is_open = matches!(merged, Err(ApplyError::Unanswered { .. }));
    assert!(!is_open, "something is asked for that nobody was asked");
    let merged = merged.ok()?;
    snapshot_from_database(&merged);
    save(&merged);
    Some(merged)
}

/// Protected values are encrypted one after the other over the whole document,
/// and some of what is in a file is left out when it is read. That must not
/// show in any other value: it would be a wrong password, and saved as one.
///
/// So every vault is read twice, with those values encrypted and with them as
/// they are.
fn read_every_value(rng: &mut StdRng) {
    let mut tree = vault();
    for _ in 0..rng.random_range(0..4) {
        tree.change(rng);
    }
    let is_kdbx3 = rng.random_range(0..4) == 0;
    let _ = check_every_value(tree, is_kdbx3);
}

/// Whether the vault opens. If it does, every value is the right one, also
/// after saving.
fn check_every_value(vault: Element, is_kdbx3: bool) -> bool {
    let [plain, encrypted] = [false, true].map(|is_encrypted| {
        let file = vault.clone().seal(is_kdbx3, is_encrypted);
        KeePassRepository::open_bytes(&file, PASSWORD, None)
    });
    assert_eq!(plain.is_ok(), encrypted.is_ok());
    let (Ok(plain), Ok(encrypted)) = (plain, encrypted) else {
        return false;
    };
    assert_same(encrypted.database(), plain.database());
    save(encrypted.database());
    true
}

#[test]
fn a_value_nobody_touched_stays_as_it_is() {
    for_every_seed(400, read_every_value);
}

/// What real programs have written: earlier versions with a history of their
/// own, an entry that is there twice, and a file that is not there.
#[test]
fn what_is_left_out_changes_nothing_else() {
    let mut vault = vault();
    let history = vault.first("History").clone();
    for version in &mut vault.first("History").children {
        version.children.push(history.clone());
    }
    let mut entry = vault.first("Entry").clone();
    entry.first("Binary").first("Value").attributes = "Ref=\"99\"".into();
    let root = vault.first("Group");
    let before_the_others = root.children.iter().position(|child| child.name == "Entry");
    root.children
        .insert(before_the_others.expect("an entry"), entry);

    // A protected text can have blanks in it, like the line breaks of Base64.
    let description = vault.first("DatabaseDescription");
    assert_eq!(description.children[0].text, "For tests");
    description.attributes = "Protected=\"True\"".into();

    for is_kdbx3 in [false, true] {
        assert!(check_every_value(vault.clone(), is_kdbx3));
    }
}

#[test]
fn no_vault_ends_the_app() {
    for_every_seed(400, open_use_merge_and_save);
}

/// Without the right password the contents are noise. The only bytes a KDBX 3
/// file has to tell are in its header, where anybody can take them out.
#[test]
fn a_kdbx3_file_without_its_password_is_an_error() {
    let mut xml = String::new();
    vault().write(&mut xml);
    let mut file = Kdbx3::new(xml.into_bytes());
    let payload = file.payload();
    let open = |file: &Kdbx3, password| {
        KeePassRepository::open_bytes(&file.seal(&payload), password, None)
    };
    assert!(open(&file, PASSWORD).is_ok());
    assert!(open(&file, "another").is_err());

    for start in [vec![], vec![0; 1], vec![0; 60_000]] {
        for (kind, value) in &mut file.header {
            if *kind == 9 {
                *value = start.clone();
            }
        }
        for password in [PASSWORD, "another", "a third"] {
            assert!(open(&file, password).is_err());
        }
    }
}

/// An icon in every format the app shows.
fn icons() -> [Vec<u8>; 3] {
    use crate::custom_icon::tests::{plain_ico, png};
    [png(16, 16), plain_ico(16), png_with_a_palette()]
}

/// The parts of a PNG, each with its name.
type Chunks = Vec<([u8; 4], Vec<u8>)>;

fn png_of(chunks: &Chunks) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in chunks {
        let mut checksum = flate2::Crc::new();
        checksum.update(name);
        checksum.update(data);
        png.extend((data.len() as u32).to_be_bytes());
        png.extend(name);
        png.extend(data);
        png.extend(checksum.sum().to_be_bytes());
    }
    png
}

fn chunks_of(png: &[u8]) -> Chunks {
    let mut chunks = Vec::new();
    let mut at = 8;
    while let Some(head) = png.get(at..at + 8) {
        let (length, name) = head.split_at(4);
        let length = u32::from_be_bytes(length.try_into().expect("4 bytes")) as usize;
        let data = png[at + 8..at + 8 + length].to_vec();
        chunks.push((name.try_into().expect("4 bytes"), data));
        at += 12 + length;
    }
    chunks
}

fn png_with_a_palette() -> Vec<u8> {
    let header = [0, 0, 0, 8, 0, 0, 0, 8, 2, 3, 0, 0, 0];
    let lines = [0, 0b0001_1011, 0b1110_0100].repeat(8);
    png_of(&vec![
        (*b"IHDR", header.to_vec()),
        (*b"PLTE", vec![0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]),
        (*b"tRNS", vec![0, 128]),
        (*b"IDAT", seal::deflate(&lines)),
        (*b"IEND", vec![]),
    ])
}

/// Decode an icon like GPUI before it draws one. What the app makes of an icon
/// is always a small PNG, whatever the vault has.
fn draw(icon: &FaviconImage) {
    assert_eq!(icon.image().format(), gpui::ImageFormat::Png);
    let drawn = tiny_skia::Pixmap::decode_png(icon.image().bytes()).expect("a picture");
    assert_eq!((drawn.width(), drawn.height()), icon.pixels());
    assert!(drawn.width().max(drawn.height()) <= 64);
}

fn show_a_damaged_icon(rng: &mut StdRng) {
    let mut icon = icons().choose(rng).expect("an icon").clone();
    for _ in 0..rng.random_range(1..4) {
        // With the right checksums, or nothing gets past them.
        if icon.starts_with(b"\x89PNG") && rng.random_range(0..4) != 0 {
            let mut chunks = chunks_of(&icon);
            let at = rng.random_range(0..chunks.len());
            match rng.random_range(0..6) {
                0 => drop(chunks.remove(at)),
                1 => chunks.insert(at, chunks[at].clone()),
                2 => {
                    let other = rng.random_range(0..chunks.len());
                    chunks.swap(at, other);
                }
                3 => {
                    let mut lines = vec![0; rng.random_range(0..600)];
                    rng.fill_bytes(&mut lines);
                    for chunk in &mut chunks {
                        if chunk.0 == *b"IDAT" {
                            chunk.1 = seal::deflate(&lines);
                        }
                    }
                }
                _ => change_bytes(&mut chunks[at].1, rng),
            }
            icon = png_of(&chunks);
            if chunks.is_empty() {
                break;
            }
        } else {
            change_bytes(&mut icon, rng);
            if icon.starts_with(b"\x89PNG") {
                break;
            }
        }
    }
    if let Some(icon) = crate::custom_icon::decode(&icon) {
        draw(&icon);
    }
}

#[test]
fn no_icon_ends_the_app() {
    for_every_seed(2_000, show_a_damaged_icon);
}
