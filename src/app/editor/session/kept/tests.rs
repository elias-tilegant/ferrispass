use chrono::NaiveDate;
use keepass::Database;

use super::*;
use crate::app::editor::EditKind;
use crate::app::editor::testing::{copy_editor, editor, field, new_editor, system};
use crate::app::kinds::{KEY_NUMBER, KEY_PIN, ServerProgram};
use crate::keepass::packed::tests::Dice;
use crate::keepass::password_rule::{PasswordRule, RuleKind};
use crate::keepass::{EntryDraft, EntryFile};

const RUNS: u64 = 300;

/// The first folder of a vault. Another one each time.
fn a_root() -> GroupId {
    Database::new().root().id()
}

impl Draft {
    /// All of a form, for whoever compares two of them. It is the same whatever
    /// session of its vault it is about.
    pub(crate) fn all_of(session: &EditSession, odd_date: &Option<Zeroizing<String>>) -> Vec<u8> {
        let root = a_root();
        let bytes = Self::bytes_of(session, odd_date, root);
        let any = unpack(&[0; 8]).expect("a number");
        let draft = Self::of_bytes(&bytes, any, root).expect("it is whole");
        // Without the mark of the vault, which is another one each time.
        Self::bytes_of(&draft.session, &draft.odd_date, root)[16..].to_vec()
    }
}

fn bytes(session: &EditSession, root: GroupId) -> Zeroizing<Vec<u8>> {
    Draft::bytes_of(session, &None, root)
}

fn file(name: &str) -> EntryFile {
    EntryFile::new(name, Zeroizing::new(name.as_bytes().to_vec())).expect("a small file")
}

/// Everything somebody can do in the form, and a bit more than once.
fn a_step(session: &mut EditSession, dice: &mut Dice, rolls: bool) {
    let texts = [
        "",
        "a",
        "Büro 7",
        "04/31",
        "12/30",
        "4711",
        "10.0.0.7:22",
        "ssh://host",
        "p\u{0}w",
        "https://mail.example.org/x?y",
    ];
    let text = texts[dice.below(texts.len())];
    match dice.below(16) {
        0..=4 => {
            let fields = [
                FormField::Entry(EntryField::Title),
                FormField::Entry(EntryField::Username),
                FormField::Entry(EntryField::Password),
                FormField::Entry(EntryField::Url),
                FormField::Entry(EntryField::Notes),
                FormField::Entry(EntryField::OneTimeCode),
                FormField::Entry(EntryField::Expires),
                FormField::Entry(EntryField::Extra(KEY_NUMBER.into())),
                FormField::Entry(EntryField::Extra(KEY_PIN.into())),
                FormField::Address,
                FormField::Port,
            ];
            session.set_text(fields[dice.below(fields.len())].clone(), text);
        }
        5 | 6 => session.set_kind(EditKind::ALL[dice.below(EditKind::ALL.len())]),
        7 => {
            let additions = session.additions();
            if !additions.is_empty() {
                session.add(additions[dice.below(additions.len())]);
            }
        }
        8 => {
            let row = session.add_extra(field("", text));
            if dice.below(2) == 0 {
                session.set_extra(row, field("PIN 2", text));
            }
        }
        9 => {
            let slots: Vec<_> = session.lines().into_iter().flatten().collect();
            let removable: Vec<_> = slots.iter().filter(|slot| slot.removable).collect();
            if !removable.is_empty() {
                session.remove(removable[dice.below(removable.len())]);
            }
        }
        10 if rolls => session.roll_password(PasswordRule::new(RuleKind::Mixed)),
        10 => {}
        11 => {
            let all = ServerProgram::ALL;
            session.set_connect_with(all[dice.below(all.len())]);
        }
        12 => {
            session.add_file(file(["a.pdf", "b.txt"][dice.below(2)]));
        }
        13 => session.set_folder(["", "somewhere"][dice.below(2)]),
        14 => session.set_tags(vec![text.to_string()]),
        _ => {
            let changes = session.changes();
            if !changes.is_empty() {
                session.take_back(&changes[dice.below(changes.len())].clone());
            }
        }
    }
}

fn a_session(dice: &mut Dice) -> EditSession {
    let card = EntryDraft {
        title: "Card".into(),
        custom_fields: vec![field(KEY_NUMBER, "4111"), field("", "without a name")],
        files: vec![file("a.pdf")],
        tags: vec!["one".into()],
        expires: NaiveDate::from_ymd_opt(2030, 1, 31).and_then(|day| day.and_hms_opt(1, 2, 3)),
        ..EntryDraft::default()
    };
    match dice.below(5) {
        0 => editor(&system()),
        1 => editor(&card),
        2 => copy_editor(&card),
        3 => copy_editor(&system()),
        _ => new_editor(EditKind::ALL[dice.below(EditKind::ALL.len())]),
    }
}

/// Whatever somebody did in the form, the same form comes back, and it goes on
/// as the first one would have.
#[test]
fn any_form_comes_back_as_it_was() {
    let mut changed = 0;
    for run in 0..RUNS {
        let mut dice = Dice(run);
        let mut before = a_session(&mut dice);
        for _ in 0..dice.below(20) {
            a_step(&mut before, &mut dice, true);
        }
        let root = a_root();
        let packed = bytes(&before, root);
        let vault = before.vault();
        let mut after = Draft::of_bytes(&packed, vault, root)
            .expect("it is whole")
            .session;

        assert!(*bytes(&after, root) == *packed, "run {run}");
        for _ in 0..5 {
            assert!(after.fields() == before.fields(), "run {run}");
            assert!(after.fields_in_file() == before.fields_in_file());
            assert_eq!(after.folder(), before.folder());
            assert_eq!(after.kind(), before.kind());
            assert_eq!(after.changes(), before.changes(), "run {run}");
            assert_eq!(after.is_unsaved(), before.is_unsaved());
            assert_eq!(after.rolled(), before.rolled());
            assert_eq!(after.entry_id(), before.entry_id());
            assert_eq!(after.is_new_copy(), before.is_new_copy());
            assert_eq!(after.lines(), before.lines(), "run {run}");
            assert_eq!(after.unready(), before.unready(), "run {run}");
            assert!(after.to_save() == before.to_save(), "run {run}");
            changed += usize::from(after.has_changes());
            // The same things done to both. A password that is rolled would be
            // another one each time.
            let start = dice.0;
            a_step(&mut before, &mut dice, false);
            dice.0 = start;
            a_step(&mut after, &mut dice, false);
        }
    }
    assert!(changed > 500, "only {changed} forms had a change");
}

/// A date nobody can read is in no form, and it is what somebody typed.
#[test]
fn an_unreadable_date_comes_back() {
    let session = editor(&system());
    let odd = Some(Zeroizing::new("31.2.".to_string()));
    let root = a_root();
    let packed = Draft::bytes_of(&session, &odd, root);
    let draft = Draft::of_bytes(&packed, session.vault(), root).expect("it is whole");
    assert_eq!(draft.odd_date, odd);
}

/// The vault was read from its file again, and it is another session of it. A
/// save has to go into that one.
#[test]
fn it_goes_on_in_the_vault_that_is_open_now() {
    let session = editor(&system());
    let now = editor(&system()).vault();
    let root = a_root();
    let draft = Draft::of_bytes(&bytes(&session, root), now, root).expect("it is whole");
    assert_eq!(draft.session.vault(), now);
    assert_ne!(session.vault(), now);
}

/// Another vault can lie where the one of the draft was, even with the same
/// master password.
#[test]
fn it_is_for_no_other_vault() {
    let session = editor(&system());
    let packed = bytes(&session, a_root());
    let other = Draft::of_bytes(&packed, session.vault(), a_root()).err();
    assert_eq!(other, Some(NoDraft::OfAnotherVault));
}

/// Whatever is missing or on top, nothing half comes back and nothing panics.
#[test]
fn damaged_bytes_are_no_draft() {
    let mut session = copy_editor(&system());
    session.add_file(file("a.pdf"));
    let root = a_root();
    let packed = bytes(&session, root);
    let vault = session.vault();
    let why = |bytes: &[u8]| Draft::of_bytes(bytes, vault, root).err();
    for end in 0..packed.len() {
        assert_eq!(why(&packed[..end]), Some(NoDraft::Damaged), "{end}");
    }
    let more = Zeroizing::new([packed.as_slice(), &[0]].concat());
    assert_eq!(why(&more), Some(NoDraft::Damaged));
    let mut dice = Dice(3);
    for _ in 0..2_000 {
        let mut other = packed.clone();
        let at = dice.below(other.len());
        other[at] = dice.below(256) as u8;
        let _ = Draft::of_bytes(&other, vault, root);
    }
}

/// What the lock does on the thread of the window, with the largest file that
/// can be added, with a vault as large as one can be, and with as much as an
/// entry can have to be edited.
///
/// `cargo test --release --lib -- --ignored --nocapture a_large_draft_is_sealed`
#[test]
#[ignore = "a measurement, for a release build"]
fn a_large_draft_is_sealed() {
    use std::time::Instant;

    use crate::keepass::draft_key::DraftKey;

    let cost = keepass::config::DatabaseConfig::default().kdf_config;
    let vault = || keepass::DatabaseKey::new().with_password("pw");
    let key = DraftKey::make(cost, vault()).expect("a key");
    let root = a_root();
    for (count, megabytes) in [(0, 0), (1, 10), (10, 10), (25, 10), (100, 10)] {
        let mut dice = Dice(1);
        let files = (0..count).map(|number| {
            let mut bytes = vec![0u8; megabytes * 1_000_000];
            for piece in bytes.chunks_mut(4_096) {
                piece[0] = dice.below(256) as u8;
            }
            EntryFile::new(&format!("{number}.pdf"), Zeroizing::new(bytes)).expect("a file")
        });
        let mut session = editor(&EntryDraft {
            files: files.collect(),
            ..system()
        });
        session.set_text(EntryField::Title, "changed");
        let mut runs = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            let packed = bytes(&session, root);
            let wrote = started.elapsed();
            let size = packed.len();
            let sealed = key.seal(packed).expect("sealed");
            let all = started.elapsed();
            let started = Instant::now();
            let opened = key.open(&sealed).expect("opened");
            let draft = Draft::of_bytes(&opened, session.vault(), root).expect("whole");
            assert_eq!(draft.session.changes(), session.changes());
            runs.push((all, wrote, started.elapsed(), size));
        }
        runs.sort_unstable();
        let (all, wrote, back, size) = runs[2];
        eprintln!(
            "{count} files, {size} bytes: sealed in {all:?} ({wrote:?} of that written), back in {back:?}"
        );
    }
}
