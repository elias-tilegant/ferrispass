//! Which production systems somebody has said yes to.
//!
//! The main window and quick access both ask before the first sign-in to a
//! production system. The yes belongs to the system, not to the entry it was
//! given on and not to the window that asked: two entries that sign in to the
//! same system ask once, and an entry that leads somewhere else by now asks
//! again. It counts until the vault locks.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use sha2::{Digest as _, Sha256};

use super::kinds::EntryKind;
use super::read::VaultSession;
use crate::domain::VaultEntry;
use crate::launch::sap::Logon;

/// What a sign-in goes to: the server, the instance, the system, the client
/// and the user, as SAP GUI gets them.
///
/// Some of them can be fields the vault protects, so this keeps a digest and
/// none of the values. There is no `Debug`: it belongs in no log.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SignInTarget([u8; 32]);

impl SignInTarget {
    /// `kind` is what the whole entry is, protected fields included. `None`
    /// when SAP GUI could not sign in with the entry.
    pub fn of(entry: &VaultEntry, kind: &EntryKind) -> Option<Self> {
        let EntryKind::Sap(system) = kind else {
            return None;
        };
        let logon = Logon::read(entry).ok()?;
        let sid = system.sid.as_ref().map(|sid| sid.as_str());
        let mut digest = Sha256::new();
        for part in [
            // Neither a server nor a user becomes another one by its case.
            logon.host.to_lowercase().as_str(),
            &logon.port,
            sid.unwrap_or_default(),
            &logon.client,
            &logon.user.trim().to_uppercase(),
        ] {
            // The length keeps the end of one apart from the start of the next.
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part.as_bytes());
        }
        Some(Self(digest.finalize().into()))
    }

    /// Some system, for a test that needs no entry.
    #[cfg(test)]
    pub(crate) fn for_test(system: u8) -> Self {
        Self([system; 32])
    }
}

/// The systems somebody said yes to, each with the vault it was said in for
/// as long as that one is unlocked. Every clone is the same list: `AppState`
/// has it, and the models of both windows read it and add to it.
#[derive(Clone, Default)]
pub struct Confirmed(Rc<RefCell<HashSet<(VaultSession, SignInTarget)>>>);

impl Confirmed {
    pub fn contains(&self, vault: VaultSession, target: SignInTarget) -> bool {
        self.0.borrow().contains(&(vault, target))
    }

    /// The other window hears of it with the next change of `AppState`,
    /// which every sign-in is.
    pub fn add(&self, vault: VaultSession, target: SignInTarget) {
        self.0.borrow_mut().insert((vault, target));
    }

    /// One vault goes, and what was said in it. The others stay unlocked.
    pub(crate) fn forget_vault(&self, vault: VaultSession) {
        self.0.borrow_mut().retain(|(said_in, _)| *said_in != vault);
    }

    /// Every vault locks.
    pub(crate) fn forget(&self) {
        self.0.borrow_mut().clear();
    }
}

impl std::fmt::Debug for Confirmed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Confirmed({})", self.0.borrow().len())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use proptest::prelude::*;
    use proptest::sample::select;

    use super::*;
    use crate::app::kinds;
    use crate::app::kinds::{SapRole, Sid, role_from_sid};
    use crate::domain::{ByName, CustomField};

    fn target(username: &str, fields: &[(&str, &str)]) -> Option<SignInTarget> {
        let entry = VaultEntry {
            title: "NHP 100".into(),
            username: username.into(),
            custom_fields: fields
                .iter()
                .map(|(key, value)| CustomField {
                    key: (*key).into(),
                    value: (*value).into(),
                    protected: false,
                })
                .collect(),
            ..Default::default()
        };
        SignInTarget::of(&entry, &kinds::classify(&entry, None))
    }

    const HOST: (&str, &str) = ("SAP_HOST", "nhp.example");
    const INSTANCE: (&str, &str) = ("SAP_INSTANCE", "00");

    #[test]
    fn each_part_of_a_sign_in_makes_another_target() {
        let same = target("NORA", &[HOST, INSTANCE]).expect("a sign-in");
        for (what, other) in [
            (
                "host",
                target("NORA", &[("SAP_HOST", "x.example"), INSTANCE]),
            ),
            ("instance", target("NORA", &[HOST, ("SAP_INSTANCE", "01")])),
            (
                "system",
                target("NORA", &[HOST, INSTANCE, ("SAP_SID", "NHX")]),
            ),
            (
                "client",
                target("NORA", &[HOST, INSTANCE, ("SAP_CLIENT", "200")]),
            ),
            ("user", target("OTTO", &[HOST, INSTANCE])),
            (
                "own user",
                target("NORA", &[HOST, INSTANCE, ("SAP_USER", "OTTO")]),
            ),
        ] {
            assert!(other.is_some_and(|other| other != same), "{what}");
        }
    }

    #[test]
    fn the_same_sign_in_written_differently_is_one_target() {
        let same = target("NORA", &[HOST, INSTANCE, ("SAP_CLIENT", "001")]);
        assert!(same.is_some());
        for (what, other) in [
            (
                "host",
                target(
                    "NORA",
                    &[
                        ("SAP_HOST", " NHP.Example "),
                        INSTANCE,
                        ("SAP_CLIENT", "001"),
                    ],
                ),
            ),
            (
                "instance",
                target(
                    "NORA",
                    &[HOST, ("SAP_INSTANCE", "3200"), ("SAP_CLIENT", "001")],
                ),
            ),
            (
                "client",
                target("NORA", &[HOST, INSTANCE, ("SAP_CLIENT", "1")]),
            ),
            (
                "user",
                target("nora", &[HOST, INSTANCE, ("SAP_CLIENT", "001")]),
            ),
            (
                "own user",
                target(
                    "OTTO",
                    &[HOST, INSTANCE, ("SAP_CLIENT", "001"), ("SAP_USER", "NORA")],
                ),
            ),
        ] {
            assert!(other == same, "{what}");
        }
    }

    /// One of these words, or two, some of them so far apart that the second is
    /// where nobody looks.
    fn text(words: &'static [&'static str]) -> impl Strategy<Value = String> {
        let blanks = || prop_oneof![8 => 0..3_usize, 1 => 9_990..10_003_usize];
        let word = move || select(words);
        let more = prop_oneof![4 => Just("").boxed(), 1 => word().boxed()];
        let parts = (blanks(), word(), blanks(), more);
        parts.prop_map(|(before, word, between, more)| {
            let blanks = |count| " ".repeat(count);
            format!("{}{word}{}{more}", blanks(before), blanks(between))
        })
    }

    /// Entries somebody has prepared: what makes them a system is out of sight,
    /// in a value or behind a thousand other fields, or protected.
    pub(crate) fn prepared_entries() -> impl Strategy<Value = VaultEntry> {
        let field = |key: &'static str, often: u32, words| {
            let field = (text(words), any::<bool>()).prop_map(move |(value, protected)| {
                Some(CustomField {
                    key: key.into(),
                    value,
                    protected,
                })
            });
            prop_oneof![often => field, 2 => Just(None)]
        };
        let fields = (
            field("SAP_HOST", 20, &["nhp.example", "x.example"]),
            field("SAP_INSTANCE", 20, &["00", "42"]),
            field("SAP_CLIENT", 3, &["100", "1", "200"]),
            field("SAP_USER", 2, &["NORA", "OTTO"]),
            field("SAP_LANG", 1, &["DE", "EN"]),
            field("SAP_EXPERT", 1, &["false", "yes"]),
            field("SAP_SID", 3, &["NHP", "NHQ", "NHX", "nhp"]),
            field("SAP_ROLE", 2, &["PRD", "QAS", "prd", "x"]),
        );
        let others = (
            prop_oneof![4 => Just(0_usize), 1 => 990..1_001_usize, 1 => Just(1_500)],
            select(vec!["A", "SAP_J", "Z"]),
        );
        let title = text(&["Finance", "NHP 100", "NHQ 100", "NHP", "100", "old"]);
        let entry = (title, text(&["nora", "", "N.WEISS"]), fields, others);
        entry.prop_map(|(title, username, fields, (count, before))| {
            let (host, instance, client, user, lang, expert, sid, role) = fields;
            let own = [host, instance, client, user, lang, expert, sid, role];
            let others = (0..count).map(|at| CustomField {
                key: format!("{before}{at:04}"),
                value: "PRD".into(),
                protected: false,
            });
            let mut custom_fields: Vec<_> = own.into_iter().flatten().chain(others).collect();
            custom_fields
                .sort_by(|one, other| ByName::exactly(&one.key).cmp(&ByName::exactly(&other.key)));
            VaultEntry {
                title,
                username,
                custom_fields,
                has_password: true,
                ..VaultEntry::default()
            }
        })
    }

    /// Whether this is a production system, for somebody who reads the entry
    /// to its last letter.
    pub(crate) fn is_production_in_full(entry: &VaultEntry) -> bool {
        let all_of = |key: &str| {
            let field = entry.custom_fields.iter().find(|field| field.key == key)?;
            Some(field.value.trim())
        };
        let from_title = || {
            let sid = Sid::parse(entry.title.get(..3)?)?;
            let (_, rest) = entry.title.split_at(3);
            let word = rest.split_whitespace().next()?;
            let is_client = word.len() == 3 && word.bytes().all(|digit| digit.is_ascii_digit());
            (is_client && rest.starts_with(' ')).then_some(sid)
        };
        let role = all_of("SAP_ROLE").and_then(SapRole::parse);
        let sid = all_of("SAP_SID").and_then(Sid::parse).or_else(from_title);
        role.or_else(|| role_from_sid(&sid?)) == Some(SapRole::Prd)
    }

    /// The launch file of an entry, by its parameters, or `None` when there is
    /// no launch.
    pub(crate) fn launched(entry: &VaultEntry) -> Option<impl Fn(&str) -> String> {
        let logon = Logon::read(entry).ok()?;
        let file = logon
            .launch_file(crate::launch::Password::Handed("pw"))
            .expect("no sign that is refused");
        Some(move |name: &str| {
            let mut parts = file.split('&').filter_map(|part| part.split_once('='));
            let part = parts.find_map(|(of, value)| (of == name).then_some(value));
            part.unwrap_or_default().to_string()
        })
    }

    proptest! {
        /// What decided whether somebody is asked, and what the yes was said
        /// to, is what the launch does.
        #[test]
        fn a_launch_does_what_the_question_was_about(entry in prepared_entries()) {
            let kind = kinds::classify(&entry, None);
            let target = SignInTarget::of(&entry, &kind);
            let Some(says) = launched(&entry) else {
                prop_assert!(target.is_none());
                return Ok(());
            };
            prop_assert!(target.is_some());
            prop_assert_eq!(kind.is_production(), is_production_in_full(&entry));
            let EntryKind::Sap(system) = kind else {
                return Err(TestCaseError::fail("it signs in to a system"));
            };
            let of = |value: &Option<String>| value.clone().unwrap_or_default();
            let instance = of(&system.instance);
            let before = if instance.len() == 2 { "32" } else { "" };
            let server = format!("/H/{}/S/{before}{instance}", of(&system.host));
            prop_assert_eq!(says("conn"), server);
            let user = of(&system.user).trim().to_string();
            prop_assert_eq!(says("user").trim().to_string(), user);
            prop_assert_eq!(says("lang"), of(&system.lang));
            // A client that only the title says is not in the file.
            let has_client = entry.custom_fields.iter().any(|field| {
                field.key == "SAP_CLIENT" && !field.value.trim().is_empty()
            });
            let client = system.client.filter(|_| has_client);
            prop_assert_eq!(says("clnt"), of(&client));
        }
    }

    /// Whoever decides whether to ask looks at the start of a value. So no
    /// launch may take what is behind ten thousand blanks, and what is behind
    /// a thousand other fields counts for both.
    #[test]
    fn nothing_signs_in_to_production_unasked() {
        let blanks = " ".repeat(10_000);
        let behind = |value: &str| format!("{blanks}{value}");
        let others = |before: &str| -> Vec<(String, String)> {
            let key = |at| format!("{before}{at:04}");
            (0..1_000).map(|at| (key(at), "x".to_string())).collect()
        };
        let system = |sid: &str, role: &str| -> Vec<(String, String)> {
            let fields = [HOST, INSTANCE, ("SAP_ROLE", role), ("SAP_SID", sid)];
            let owned = |(key, value): (&str, &str)| (key.into(), value.into());
            fields.map(owned).into()
        };
        for (what, more, fields) in [
            ("a system far away", vec![], system(&behind("NHP"), "")),
            ("a role far away", vec![], system("NHX", &behind("PRD"))),
            ("all of it after others", others("A"), system("NHP", "")),
            (
                "the system after others",
                others("SAP_J"),
                system("NHP", ""),
            ),
        ] {
            let mut fields = [more, fields].concat();
            // As an entry that was read from a vault has them.
            fields
                .sort_by(|(one, _), (other, _)| ByName::exactly(one).cmp(&ByName::exactly(other)));
            let fields = fields.into_iter().map(|(key, value)| CustomField {
                key,
                value,
                protected: false,
            });
            let entry = VaultEntry {
                title: "Finance".into(),
                custom_fields: fields.collect(),
                ..VaultEntry::default()
            };
            let asks = kinds::classify(&entry, None).is_production();
            assert!(asks || Logon::read(&entry).is_err(), "{what}");
        }
        // The title says which system it is when no field does.
        let mut entry = VaultEntry {
            title: "NHP 100".into(),
            custom_fields: [HOST, INSTANCE]
                .map(|(key, value)| CustomField {
                    key: key.into(),
                    value: value.into(),
                    protected: false,
                })
                .into(),
            ..VaultEntry::default()
        };
        assert!(kinds::classify(&entry, None).is_production());
        assert!(Logon::read(&entry).is_ok());
        entry.title = format!("NHP{blanks}100");
        assert!(!kinds::classify(&entry, None).is_production());
        assert!(Logon::read(&entry).is_err());
    }

    #[test]
    fn an_entry_sap_gui_cannot_sign_in_with_has_no_target() {
        assert!(target("NORA", &[HOST]).is_none());
        assert!(target("NORA", &[INSTANCE]).is_none());
        assert!(target("NORA", &[]).is_none());
    }
}
