//! "Differences" as a list of the window: what a row looks like, which one is
//! selected, and that none of them is an entry.

use std::collections::HashSet;

use uuid::Uuid;

use super::super::differences::{GoesTo, order};
use super::differences::{SECRET, one_of_each};
use super::*;
use crate::app::OpenVaultId;
use crate::app::differences::made_up::MadeUp;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Kind, Question, Thing};

/// The vault with one of each, and everything still to decide.
pub(super) fn asked() -> Window {
    let (document, questions) = one_of_each();
    let mut window = open(document);
    window.is_asked(questions);
    window
}

impl Window {
    pub(super) fn is_asked(&mut self, questions: Vec<Question>) {
        self.state
            .make_up(self.shown_vault(), MadeUp::new(questions));
    }

    /// What there is to decide now.
    pub(super) fn to_decide(&self) -> MadeUp {
        let all = self.state.made_up(self.shown_vault());
        all.unwrap_or_else(|| MadeUp::new(Vec::new()))
    }

    pub(super) fn shown_vault(&self) -> OpenVaultId {
        let shown = self.state.open_vault().expect("open").id();
        OpenVaultId::of(shown.session()).expect("a vault")
    }

    /// Something in the questions changes, here or on the other side.
    pub(super) fn decide(&mut self, change: impl FnOnce(&mut MadeUp)) -> Refreshed {
        self.changes(change);
        self.refresh()
    }

    /// The same before the window has looked at it.
    pub(super) fn changes(&mut self, change: impl FnOnce(&mut MadeUp)) {
        let mut all = self.to_decide();
        change(&mut all);
        self.state.make_up(self.shown_vault(), all);
    }

    /// Somebody presses this answer, on the page about one question or about
    /// all of them.
    pub(super) fn answers(&mut self, side: Side) {
        let all = self.vm.answering_all();
        let is_for_all = all.is_some();
        let all = all.map(|all| (all.vault, all.about, all.stamp));
        let one = self.vm.answering(side);
        let one = one.map(|one| (one.vault, vec![one.about], one.stamp));
        let Some((vault, things, stamp)) = all.or(one) else {
            return;
        };
        self.state.answer_for_test(vault, &things, side, stamp);
        if is_for_all {
            self.vm.all_are_answered();
        }
    }

    pub(super) fn go_to_differences(&mut self) {
        self.vm.go_to_differences(self.shown_vault(), None);
        self.refresh();
    }

    /// The name on the row that is selected.
    fn at(&self) -> Option<String> {
        let row = self.list().difference(self.vm.selected()?)?;
        Some(format!("{}: {}", row.line.name, row.line.what))
    }
}

const ROWS: [&str; 7] = [
    "Buchladen: Password",
    "Filme: Deleted on this Mac",
    "Mail: Deleted in iCloud Drive",
    "NHP 100: Password · Haushalt",
    "NHP 100: Password · Urlaub",
    "Haushalt: Folder, Name",
    "Earlier versions per entry: Vault settings",
];

/// Nothing in the list is an entry without a name: a folder, a setting and an
/// entry this Mac has deleted say what they are, and two of the same name say
/// where they are.
#[test]
fn every_row_looks_like_what_it_is() {
    let mut window = asked();
    window.go_to_differences();
    assert_eq!(window.lines(), ROWS);

    let pictures: Vec<_> = (window.list().items.iter())
        .map(|item| match item {
            ListItem::Difference(row) => row.picture.as_ref().map(|picture| {
                let letter = picture.letter.as_ref();
                let sid = picture.sid.as_ref().map(|sid| sid.as_str().to_string());
                (picture.kind, letter.map(|it| it.as_str().to_string()), sid)
            }),
            _ => panic!("only questions"),
        })
        .collect();
    let website = |letter: &str| Some((ListKind::Web, Some(letter.to_string()), None));
    let system = Some((ListKind::Sap, None, Some("NHP".to_string())));
    assert_eq!(
        pictures,
        [
            website("B"),
            website("F"),
            website("M"),
            system.clone(),
            system,
            None,
            None
        ]
    );

    let says = |at: usize| match &window.list().items[at] {
        ListItem::Difference(row) => row.line.says.clone(),
        _ => panic!("only questions"),
    };
    assert_eq!(says(1), "Filme, Deleted on this Mac, open");
    assert_eq!(says(5), "Haushalt, Folder, Name, open");
}

/// Two of a name stand in the order of their folders. They come in that of their
/// ids, which nobody sees.
#[test]
fn two_of_a_name_are_in_order() {
    let (_, mut all) = one_of_each();
    for _ in 0..2 {
        all.swap(3, 4);
        let (order, _) = order(&all);
        let of = |place: usize| all[order[place]].folders.join("/");
        assert_eq!([of(3), of(4)], ["Haushalt", "Urlaub"]);
        assert!(order[..3].iter().chain(&order[5..]).is_sorted());
    }
    all[3].folders = vec!["Client 10".into()];
    all[4].folders = vec!["Client 9".into()];
    assert_eq!(order(&all).0[3..5], [4, 3]);
}

/// What the window does with the entry that is selected finds nothing, also
/// where the row is about an entry that is there.
#[test]
fn a_row_is_no_entry() {
    let mut window = asked();
    window.go_to_differences();
    let keys: Vec<EntryKey> = window.list().keys().cloned().collect();
    assert_eq!(keys.iter().collect::<HashSet<_>>().len(), ROWS.len());
    for (key, line) in keys.iter().zip(ROWS) {
        window.vm.pick(key);
        window.refresh();
        assert_eq!(window.vm.selected(), Some(key));
        assert_eq!(window.at().as_deref(), Some(line));
        assert_eq!(window.page(), &Page::Apart);
        assert!(window.page().entry().is_none() && window.page().key().is_none());
        assert!(window.vm.indexed(key).is_none());
        assert!(!window.vm.is_folder(key) && window.vm.folder_of(key).is_none());
        assert_eq!(window.vm.wants_vault(), None, "it is in no other vault");
    }
    assert_eq!(window.list().rows().count(), 0);
    assert_eq!(
        window.list().head.count,
        ROWS.len(),
        "the keys go through all"
    );
    window.vm.pick_first();
    window.vm.step(1);
    window.refresh();
    assert_eq!(window.at().as_deref(), Some(ROWS[1]));
}

/// There is nothing to say without a question, so there always is one: first
/// the one nobody has answered, and then the one next to it.
#[test]
fn one_question_is_always_selected() {
    let mut window = asked();
    window.go_to_differences();
    assert_eq!(window.at().as_deref(), Some(ROWS[0]));
    let all = window.to_decide();
    let first = all.questions[0].thing.clone();
    let mut in_folders = all.questions.iter();
    let twin = in_folders.find(|one| one.folders == ["Urlaub"]);
    let twin = twin.expect("the system for the holidays").thing.clone();

    // An answer leaves somebody where they are.
    window.decide(|all| _ = all.answers.insert(first, Side::Remote));
    assert_eq!(window.at().as_deref(), Some(ROWS[0]));
    // Whoever comes again goes on with what is open.
    window.go_to_differences();
    assert_eq!(window.at().as_deref(), Some(ROWS[1]));

    window
        .vm
        .go_to_differences(window.shown_vault(), Some(&twin));
    window.refresh();
    assert_eq!(
        window.at().as_deref(),
        Some(ROWS[4]),
        "the one they came for"
    );

    // The other side has changed its mind, and it is no question any more.
    window.decide(|all| all.questions.retain(|one| one.thing != twin));
    assert_eq!(window.at().as_deref(), Some(ROWS[5]), "what moved up");
    window.vm.pick_last();
    window.refresh();
    window.decide(|all| _ = all.questions.pop());
    assert_eq!(window.at().as_deref(), Some(ROWS[5]), "or the one above");

    // Without any of them there is no page.
    window.decide(|all| all.questions.clear());
    assert_eq!(window.vm.apart(), None);
    assert_eq!(window.vm.selected(), None);
    assert_eq!(window.list().rows().count(), 4, "the entries of the vault");
}

/// An answer leads to the next question without one, below it first and then
/// from the top, whichever have an answer. Without an answer, and after the
/// last one, nothing leads anywhere.
#[test]
fn an_answer_leads_to_the_next_open_one() {
    let mut window = asked();
    window.go_to_differences();
    let keys: Vec<EntryKey> = window.list().keys().cloned().collect();
    let things: Vec<Thing> = (window.list().items.iter())
        .map(|item| match item {
            ListItem::Difference(row) => row.line.thing.clone(),
            _ => panic!("only questions"),
        })
        .collect();
    let count = keys.len();
    for answered in 0..1_u32 << count {
        let has_answer = |at: usize| answered >> at & 1 == 1;
        let answers = (0..count).filter(|at| has_answer(*at));
        let answers = answers.map(|at| (things[at].clone(), Side::Remote));
        window.decide(|all| all.answers = answers.collect());
        for (at, key) in keys.iter().enumerate() {
            window.vm.pick(key);
            window.refresh();
            let page = window.vm.difference().expect("a question");
            let mut others = (at + 1..count).chain(0..at);
            let expected = others.find(|at| !has_answer(*at));
            let expected = expected.filter(|_| has_answer(at));
            let next = page.next.as_ref();
            let to = next.map(|next| next.to.clone());
            assert!(
                to == expected.map(|at| GoesTo::Row(keys[at].clone())),
                "{answered:b}, {at}"
            );
            if let Some((next, at)) = next.zip(expected) {
                let name = ROWS[at].split(": ").next().expect("a name");
                assert_eq!(next.label, format!("Continue with {name}"));
            }
        }
    }
}

/// A search goes through the vault, and the question is there again after it.
#[test]
fn a_search_comes_back_to_the_question() {
    let mut window = asked();
    window.go_to_differences();
    window.vm.pick_last();
    window.refresh();
    window.search("nhp");
    assert_eq!(window.titles(), ["NHP 100", "NHP 100"]);
    window.search("");
    assert_eq!(window.at().as_deref(), Some(ROWS[6]));
}

/// The head says how far somebody is, or between which two places it is while
/// there is only one question.
#[test]
fn the_head_says_how_far_somebody_is() {
    let mut window = asked();
    window.go_to_differences();
    let head = |window: &Window| {
        let head = &window.list().head;
        let scope = head.scope.as_ref().map(ToString::to_string);
        (head.name.to_string(), head.number, scope)
    };
    let says = |line: &str, count| ("Differences".to_string(), count, Some(line.into()));
    let in_short = |window: &Window| window.vm.differences().expect("the list").in_short.clone();
    assert_eq!(head(&window), says("All open", Some(7)));
    assert_eq!(in_short(&window), "All open");
    window.decide(|all| {
        let first = all.questions[0].thing.clone();
        all.answers.insert(first, Side::Local);
    });
    assert_eq!(head(&window), says("1 of 7 answered", Some(7)));
    assert_eq!(in_short(&window), "1 answered");
    window.decide(|all| all.questions.truncate(1));
    assert_eq!(
        head(&window),
        says("Between this Mac and iCloud Drive", None)
    );
    assert!(!window.refresh().any(), "nothing is worked out twice");
}

/// From a hundred entries on what is secret comes first, under a head.
#[test]
fn a_long_list_has_two_groups() {
    let mut window = asked();
    let (_, all) = one_of_each();
    let with = |kind| {
        all.iter()
            .find(|one| one.kind() == kind && one.deleted.is_none())
    };
    let secret = with(Kind::Secret).expect("two passwords");
    let other = with(Kind::Other).expect("two names");
    let questions = (0..100u128).map(|at| {
        let mut question = if at % 50 == 7 { secret } else { other }.clone();
        question.thing = Thing::Entry(Uuid::from_u128(at + 1));
        question.name = format!("Entry {at}");
        question
    });
    window.is_asked(questions.collect());
    window.go_to_differences();
    let lines = window.lines();
    assert_eq!(lines[0], "[Passwords and hidden fields]");
    assert_eq!(lines[1..3], ["Entry 7: Password", "Entry 57: Password"]);
    assert_eq!(lines[3], "[Everything else]");
    assert_eq!((lines.len(), window.list().head.count), (102, 100));
}

/// A question knows that two passwords differ, and no row says one.
#[test]
fn no_row_says_a_secret() {
    let mut window = asked();
    window.go_to_differences();
    let said: Vec<String> = (window.list().items.iter())
        .map(|item| match item {
            ListItem::Difference(row) => format!("{:?} {}", row.key, row.line.says),
            _ => String::new(),
        })
        .chain(window.lines())
        .chain([format!("{:?}", window.vm)])
        .collect();
    assert!(said.iter().all(|text| !text.contains(SECRET)));
}
