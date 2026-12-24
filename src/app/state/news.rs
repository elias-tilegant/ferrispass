//! What FerrisPass says about its own versions, as far as the state of the
//! app has a part in it: when the line "New in version 1.0" is there, what the
//! open vaults say about the rows of the page, and the page about an update.
//! The rules are in `crate::news`.

use super::*;
use crate::app::kinds::{self, EntryKind};
use crate::i18n::Language;
use crate::keepass::history_cap;
use crate::news::{self, About, Greeting, Reader, VaultFacts};

impl AppState {
    /// The line for the version that runs, and what is known of the one
    /// before.
    pub fn greeting(&self) -> &Greeting {
        &self.greeting
    }

    /// Whether the line is there. Only an unlocked FerrisPass has it.
    pub fn is_greeted(&self) -> bool {
        self.has_any_unlocked() && self.greeting.is_there(now())
    }

    /// The page about the version that runs was opened.
    pub fn news_opened(&mut self, cx: &mut Context<Self>) {
        self.change_greeting(|greeting| greeting.page_opened(now()));
        cx.notify();
    }

    /// Somebody has left it.
    pub fn news_left(&mut self, cx: &mut Context<Self>) {
        self.change_greeting(Greeting::page_left);
        cx.notify();
    }

    /// The × of the line.
    pub fn hide_the_greeting(&mut self, cx: &mut Context<Self>) {
        self.change_greeting(Greeting::hidden);
        cx.notify();
    }

    /// To be called now and then, for a FerrisPass that stays unlocked for
    /// days. It tells nobody, so a window can call it while it looks at the
    /// state.
    pub fn greeting_ages(&mut self) {
        self.change_greeting(|greeting| greeting.time_passes(now()));
    }

    /// The first unlock after an update is when the line comes.
    pub(super) fn greet(&mut self) {
        self.change_greeting(|greeting| greeting.unlocked(now()));
    }

    /// One line at a time: the one about the newer version.
    pub(super) fn a_newer_version_is_there(&mut self) {
        self.change_greeting(Greeting::a_newer_one_is_there);
    }

    fn change_greeting(&mut self, change: impl FnOnce(&mut Greeting)) {
        change(&mut self.greeting);
        news::write_down(&mut self.greeting);
    }

    /// Asks the main window for the page, from outside of it.
    pub fn ask_for_news(&mut self, about: About, cx: &mut Context<Self>) {
        self.asked_news = Some(about);
        cx.notify();
    }

    /// The page somebody has asked for, once.
    pub fn take_asked_news(&mut self) -> Option<About> {
        self.asked_news.take()
    }

    /// The open vaults, the one in the main window first.
    pub fn open_vault_ids(&self) -> Vec<OpenVaultId> {
        self.open_documents().iter().map(|(id, ..)| *id).collect()
    }

    /// The vault an emergency sheet is printed for: the one in the main window
    /// if it has a master password, or else the first that has one.
    pub fn vault_for_an_emergency_sheet(&self) -> Option<PathBuf> {
        let mut open = self.open_documents().into_iter();
        let (_, path, _) = open.find(|(_, _, document)| document.has_password())?;
        Some(path.to_owned())
    }

    /// What the open vaults say about the rows that are not for everybody. It
    /// goes through their entries, so not for every frame.
    pub fn vault_facts(&self) -> Vec<VaultFacts> {
        let open = self.open_documents().into_iter();
        open.map(|(_, path, document)| VaultFacts {
            trash: !document.trash_is_off(),
            earlier_versions: history_cap(document.database()) != Some(0),
            master_password: document.has_password(),
            sap: document
                .snapshot()
                .live_entries()
                .into_iter()
                .any(|entry| matches!(kinds::classify(entry, None), EntryKind::Sap(_))),
            sharepoint: self.is_shared(path),
        })
        .collect()
    }

    /// The page about the version that runs.
    pub fn news(&self, language: Language) -> news::Page {
        let vaults = self.vault_facts();
        let reader = Reader {
            language,
            vaults: &vaults,
        };
        news::page(
            &news::running(),
            self.greeting.before(),
            &news::inside(),
            reader,
        )
    }

    /// What the version `offered` would bring to this one.
    pub fn news_of(&self, offered: &UpdateInfo, language: Language) -> news::Brings {
        let vaults = self.vault_facts();
        let reader = Reader {
            language,
            vaults: &vaults,
        };
        offered.brings(reader)
    }

    /// Greets as after an update from `before`, for a test of what follows.
    #[cfg(test)]
    pub(crate) fn pretend_an_update_from(&mut self, found: news::Found) {
        self.greeting = Greeting::start(found, &news::running(), true);
        news::write_down(&mut self.greeting);
        if self.has_any_unlocked() {
            self.greet();
        }
    }
}

fn now() -> i64 {
    let since = crate::app::time::wall_clock().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, TestAppContext};
    use keepass::Database;

    use super::*;
    use crate::app::time::wall_clock_for_test;
    use crate::news::{Before, Found};
    use crate::update::fake;

    fn updated(cx: &mut TestAppContext) -> Entity<AppState> {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, _| {
            state.pretend_an_update_from(Found::Nothing { used_before: true });
        });
        state
    }

    fn vault(password: &str, change: impl FnOnce(&mut Database)) -> VaultDocument {
        let mut database = Database::new();
        change(&mut database);
        let snapshot = VaultSnapshot::new(crate::domain::VaultGroup::default());
        VaultDocument::new(database, snapshot, password.into(), None)
    }

    /// The way of an unlock on the lock screen.
    fn unlock(state: &Entity<AppState>, cx: &mut TestAppContext) {
        state.update(cx, |state, cx| {
            let path = std::env::temp_dir().join("greeting.kdbx");
            state.begin_open(path.clone(), cx);
            assert!(state.finish_open_attempt(path, Ok(vault("test", |_| {})), cx));
        });
    }

    fn is_greeted(state: &Entity<AppState>, cx: &TestAppContext) -> bool {
        state.read_with(cx, |state, _| state.is_greeted())
    }

    #[gpui::test]
    fn the_first_unlock_brings_the_line_and_the_page_takes_it(cx: &mut TestAppContext) {
        let state = updated(cx);
        for _ in 0..2 {
            assert!(!is_greeted(&state, cx), "not on the lock screen");
            unlock(&state, cx);
            assert!(is_greeted(&state, cx), "and there until somebody reads it");
            state.update(cx, |state, cx| assert!(state.lock_vault(cx)));
        }
        unlock(&state, cx);
        state.update(cx, |state, cx| state.news_opened(cx));
        assert!(
            is_greeted(&state, cx),
            "the chosen place while its page is open"
        );
        state.update(cx, |state, cx| assert!(state.lock_vault(cx)));
        assert!(!is_greeted(&state, cx));
        unlock(&state, cx);
        assert!(!is_greeted(&state, cx), "the lock has closed the page");
    }

    /// The first vault after an update can also come in through the window of
    /// the first start.
    #[gpui::test]
    fn a_vault_that_comes_in_behind_the_window_is_an_unlock_too(cx: &mut TestAppContext) {
        let state = updated(cx);
        state.update(cx, |state, cx| {
            let path = std::env::temp_dir().join("behind.kdbx");
            let now = crate::app::time::wall_clock();
            assert!(state.unlock_behind(path, vault("test", |_| {}), now, cx));
        });
        assert!(is_greeted(&state, cx));
    }

    #[gpui::test]
    fn a_newer_version_ends_the_greeting(cx: &mut TestAppContext) {
        fake::reset();
        let state = updated(cx);
        unlock(&state, cx);
        assert!(is_greeted(&state, cx));
        fake::next_look(Ok(None));
        state.update(cx, |state, cx| state.start_update_check(cx));
        cx.run_until_parked();
        assert!(is_greeted(&state, cx), "there was nothing newer");
        fake::next_look(Ok(Some(fake::info("99.0.0"))));
        state.update(cx, |state, cx| state.start_update_check(cx));
        cx.run_until_parked();
        assert!(!is_greeted(&state, cx));
    }

    #[gpui::test]
    fn a_week_ends_it_and_so_does_the_cross(cx: &mut TestAppContext) {
        wall_clock_for_test::reset();
        let state = updated(cx);
        unlock(&state, cx);
        wall_clock_for_test::move_forward(Duration::from_secs(6 * 24 * 60 * 60));
        state.update(cx, |state, _| state.greeting_ages());
        assert!(is_greeted(&state, cx));
        wall_clock_for_test::move_forward(Duration::from_secs(24 * 60 * 60));
        state.update(cx, |state, _| state.greeting_ages());
        assert!(!is_greeted(&state, cx));
        wall_clock_for_test::reset();
        assert!(!is_greeted(&state, cx), "the clock was set back");

        let state = updated(cx);
        unlock(&state, cx);
        state.update(cx, |state, cx| {
            state.hide_the_greeting(cx);
            assert!(!state.is_greeted());
            assert!(state.lock_vault(cx));
        });
        unlock(&state, cx);
        assert!(!is_greeted(&state, cx));
    }

    /// Without the file nobody would know tomorrow that it was there today.
    #[gpui::test]
    fn a_line_that_cannot_be_written_down_does_not_come(cx: &mut TestAppContext) {
        let state = updated(cx);
        crate::news::DISK_IS_FULL.set(true);
        unlock(&state, cx);
        assert!(!is_greeted(&state, cx));
        crate::news::DISK_IS_FULL.set(false);
        state.update(cx, |state, _| state.greeting_ages());
        assert!(is_greeted(&state, cx), "the next look tries again");
    }

    /// Each open vault counts, also the ones behind the one on the screen.
    #[gpui::test]
    fn the_open_vaults_say_what_is_true_for_them(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        let facts = |cx: &TestAppContext| state.read_with(cx, |state, _| state.vault_facts());
        assert_eq!(facts(cx), []);
        // As a vault that opens with a key file alone.
        let without = vault("", |database| {
            database.meta.recyclebin_enabled = Some(false);
            database.meta.history_max_items = Some(0);
        });
        let mut with_sap = vault("test", |_| {});
        let root = with_sap.database().root().id().to_string();
        let entry = crate::keepass::EntryDraft {
            title: "NHP 100".into(),
            ..Default::default()
        };
        with_sap.create_entry(&root, &entry).expect("an entry");
        state.update(cx, |state, _| {
            state.open_for_test("/tmp/without.kdbx".into(), without);
            state.park_active();
            state.open_for_test("/tmp/with.kdbx".into(), with_sap);
        });
        let mut facts = facts(cx);
        facts.sort_by_key(|vault| vault.sap);
        let everything = VaultFacts {
            trash: true,
            earlier_versions: true,
            master_password: true,
            sap: true,
            sharepoint: false,
        };
        assert_eq!(facts, [VaultFacts::default(), everything]);
        state.read_with(cx, |state, _| {
            assert_eq!(*state.greeting().before(), Before::None);
        });
    }

    /// Who asks for the page gets it once.
    #[gpui::test]
    fn a_wish_for_the_page_is_granted_once(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            assert_eq!(state.take_asked_news(), None);
            state.ask_for_news(About::Running, cx);
            state.ask_for_news(About::Update(Box::new(fake::info("99.0.0"))), cx);
            let last = state.take_asked_news();
            assert!(
                matches!(last, Some(About::Update(_))),
                "the last one counts"
            );
            assert_eq!(state.take_asked_news(), None);
        });
    }

    /// The sheet is for a master password, so a vault that opens with a key
    /// file alone has none. The vault in the window comes first.
    #[gpui::test]
    fn the_sheet_is_for_a_vault_with_a_master_password(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            assert_eq!(state.vault_for_an_emergency_sheet(), None);
            assert_eq!(state.open_vault_ids(), []);
            let [first, key_file, last] =
                ["/tmp/first.kdbx", "/tmp/key.kdbx", "/tmp/last.kdbx"].map(PathBuf::from);
            state.open_for_test(key_file.clone(), vault("", |_| {}));
            assert_eq!(state.vault_for_an_emergency_sheet(), None);
            for path in [&first, &last] {
                state.park_active();
                state.open_for_test(path.clone(), vault("test", |_| {}));
                let sheet = state.vault_for_an_emergency_sheet();
                assert_eq!(sheet.as_ref(), Some(path), "the one in the window");
            }
            assert_eq!(state.open_vault_ids().len(), 3);
            assert!(state.switch_to_unlocked(&key_file, cx));
            let sheet = state.vault_for_an_emergency_sheet();
            assert!(sheet == Some(first) || sheet == Some(last));
        });
    }
}
