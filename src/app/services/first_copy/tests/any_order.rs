//! Whatever happens to a first copy, and in whatever order: at the end the file
//! in the cloud, the settings on disk, the open vault and what was said agree with
//! each other, every edit is there, and nothing is still "connecting".

use rand::Rng;
use rand::rngs::StdRng;

use super::*;
use crate::app::state::{ConnectFlow, SyncStatus};

const STEPS: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Window,
    Dialog,
}

/// The vault, and what somebody has asked for so far.
struct Somebody {
    app: Bench,
    cloud: Cloud,
    /// The vault is to have a copy, and nobody has said that there is none.
    wants_a_copy: bool,
    /// Where it was asked for last. Only that place says something about it.
    asked_in: Option<Place>,
    was_locked_since: bool,
    /// An earlier copy could not be taken back, and the vault keeps it.
    keeps_one: bool,
    edits: usize,
    /// What another Mac has added, and to which file.
    theirs: Vec<(PathBuf, String)>,
    /// The sign-in that somebody has deleted from the keychain.
    deleted: Option<(String, String)>,
    /// How many copies can lie in iCloud Drive that the vault does not sync with:
    /// those from before a disconnect, and those a notice has named.
    left: usize,
    in_the_dialog: usize,
    done: Vec<&'static str>,
    /// What was said since somebody has listened. The windows look for it as
    /// soon as anything changes, and so does this.
    notices: Rc<RefCell<Vec<String>>>,
}

#[gpui::test(iterations = 200)]
fn everything_agrees_at_the_end(cx: &mut TestAppContext, mut random: StdRng) {
    let mut app = bench("any-order", cx);
    app.service = None;
    fs::create_dir(app.in_drive("")).unwrap();
    let cloud = match random.random_ratio(1, 3) {
        true => Cloud::OneDrive,
        false => Cloud::ICloudDrive,
    };
    let notices = Rc::new(RefCell::new(Vec::new()));
    let hears = notices.clone();
    cx.update(|cx| {
        let hear = move |state: Entity<AppState>, cx: &mut gpui::App| {
            let said = state.update(cx, |state, _| {
                // The path of a copy is for the button and in no sentence.
                let about = state.notice().map(|(notice, _)| notice.about.clone());
                let says = state.take_pending_notice()?;
                Some(format!("{says} {about:?}"))
            });
            hears.borrow_mut().extend(said);
        };
        cx.observe(&app.state, hear).detach();
    });
    let mut somebody = Somebody {
        app,
        cloud,
        wants_a_copy: false,
        asked_in: None,
        was_locked_since: false,
        keeps_one: false,
        edits: 0,
        theirs: Vec::new(),
        deleted: None,
        left: 0,
        in_the_dialog: 0,
        done: Vec::new(),
        notices,
    };
    for _ in 0..STEPS {
        let done = match random.random_range(0..28) {
            0..=2 => somebody.creates(cx),
            3 => somebody.creates_in_the_dialog(cx),
            4 => somebody.closes_the_window(cx),
            5 => somebody.closes_the_dialog(cx),
            6 => somebody.locks(cx),
            7 | 8 => somebody.unlocks(cx),
            9 => somebody.disconnects(cx),
            10 | 11 => somebody.edits(cx),
            12 => somebody.has_a_cloud(random.random(), cx),
            13 => {
                cx.run_until_parked();
                "everything goes on"
            }
            14 => somebody.another_mac_edits(),
            15 => {
                let steps = random.random_range(0..16);
                somebody.cancels_during_the_merge(steps, cx)
            }
            16 => somebody.locks_and_unlocks_at_once(cx),
            17 => somebody.deletes_the_sign_in(cx),
            _ => {
                cx.executor().tick();
                "a step"
            }
        };
        somebody.done.push(done);
        somebody.listens(cx);
        let can_cancel =
            somebody.app.service.is_none() || somebody.app.can_cancel_what_it_offers(cx);
        assert!(can_cancel, "{:?}", somebody.done);
    }
    somebody.waits_until_everything_is_over(cx);
    somebody.looks(cx);
}

impl Somebody {
    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        self.app.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::Open { .. })
        })
    }

    /// It can take a moment until the vault says so itself.
    fn has_one(&self, cx: &mut TestAppContext) -> bool {
        let is_to_have_one = self.wants_a_copy || self.keeps_one;
        self.app.is_tied(cx) || is_to_have_one && self.app.settings().is_some()
    }

    /// The vault has settings and does not sync, because they are just being read
    /// or lead to no sign-in. Somebody can ask for a copy all the same. They get
    /// none, and the vault keeps what it has.
    fn waits_for_its_sync(&self, cx: &mut TestAppContext) -> bool {
        self.app.state.read_with(cx, |state, _| {
            matches!(
                state.sync_status_for_test(&self.app.vault()),
                SyncStatus::Restoring | SyncStatus::Reconnect { .. }
            )
        })
    }

    fn creates(&mut self, cx: &mut TestAppContext) -> &'static str {
        if !self.is_open(cx) {
            return "-";
        }
        let has_one = self.has_one(cx);
        if self.app.service.is_none() && self.app.is_tied(cx) && !self.waits_for_its_sync(cx) {
            return "-";
        }
        self.hears_the_last_words(cx);
        if self.app.service.is_none() {
            self.app.open(cx);
            if has_one {
                self.asked_in = None;
            }
        }
        match (self.app.page(cx), self.cloud) {
            (Page::Making | Page::Syncing | Page::Done, _) => return "-",
            (Page::Where, Cloud::ICloudDrive) => self.app.to_icloud(cx),
            (Page::Where, Cloud::OneDrive) => {
                self.app.microsoft.has_signed_in.set(false);
                self.app.act(FirstCopy::one_drive, cx);
                if self.app.page(cx) == Page::SignIn {
                    self.app.sign_in(cx);
                }
            }
            _ => {}
        }
        if self.app.page(cx) == Page::Late {
            self.app.begin(FirstCopy::once_more, cx);
            return "tries the sync again";
        }
        self.app.begin(
            |copy| match copy.page() {
                Page::Plan => copy.create(),
                Page::Taken => {
                    copy.take_second();
                    copy.create()
                }
                _ => copy.once_more(),
            },
            cx,
        );
        if has_one {
            return "asks for another one";
        }
        if self.app.page(cx) == Page::Making {
            self.wants_a_copy = true;
            self.asked_in = Some(Place::Window);
            self.was_locked_since = false;
        }
        "creates"
    }

    /// The dialog is about the copy it makes until that is over.
    fn is_in_the_dialog(&self, cx: &mut TestAppContext) -> bool {
        self.app.state.read_with(cx, |state, _| {
            matches!(
                state.connect_flow(),
                Some(ConnectFlow::ICloudTransferring { .. })
            )
        })
    }

    fn creates_in_the_dialog(&mut self, cx: &mut TestAppContext) -> &'static str {
        if !self.is_open(cx) || self.is_in_the_dialog(cx) {
            return "-";
        }
        let has_one = self.has_one(cx);
        if self.app.is_tied(cx) && !self.waits_for_its_sync(cx) {
            return "-";
        }
        self.hears_the_last_words(cx);
        self.in_the_dialog += 1;
        let there = self
            .app
            .in_drive(&format!("Dialog {}.kdbx", self.in_the_dialog));
        self.app.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::Connect, cx);
            state.begin_connect_flow(cx);
            state.start_icloud_connect(cx);
            state.publish_to_icloud(self.app.vault(), there, cx);
        });
        assert!(self.is_in_the_dialog(cx), "{:?}", self.done);
        if has_one {
            self.asked_in = None;
            return "asks for another one in the dialog";
        }
        self.wants_a_copy = true;
        self.asked_in = Some(Place::Dialog);
        self.was_locked_since = false;
        "creates in the dialog"
    }

    /// That is "Cancel" as long as the page says so.
    fn closes_the_window(&mut self, cx: &mut TestAppContext) -> &'static str {
        if self.app.service.is_none() {
            return "-";
        }
        let is_under_way = matches!(self.app.page(cx), Page::Making | Page::Syncing);
        let can_cancel =
            (self.app.service()).read_with(cx, |service, _| service.copy().can_cancel());
        self.app.cancel(cx);
        self.app.service = None;
        if is_under_way && can_cancel && self.asked_in == Some(Place::Window) {
            self.wants_a_copy = false;
        }
        "closes the window"
    }

    fn closes_the_dialog(&mut self, cx: &mut TestAppContext) -> &'static str {
        if self.is_in_the_dialog(cx) && self.asked_in == Some(Place::Dialog) {
            self.wants_a_copy = false;
        }
        self.app.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        "closes the dialog"
    }

    fn locks(&mut self, cx: &mut TestAppContext) -> &'static str {
        self.app.lock(cx);
        self.was_locked_since = true;
        // The window goes with it.
        self.closes_the_window(cx);
        "locks"
    }

    fn unlocks(&mut self, cx: &mut TestAppContext) -> &'static str {
        let is_locked = self.app.state.read_with(cx, |state, _| {
            let status = state.vault_status();
            !matches!(
                status,
                VaultStatus::Open { .. } | VaultStatus::LockedPendingSave
            )
        });
        if !is_locked {
            return "-";
        }
        self.app.state.update(cx, |state, cx| {
            state.open_file_for_test(&self.app.vault());
            state.retry_sync_restore(cx);
        });
        "unlocks"
    }

    fn disconnects(&mut self, cx: &mut TestAppContext) -> &'static str {
        // A locked vault says what the settings say.
        let is_offered = match self.is_open(cx) {
            true => self.app.is_tied(cx),
            false => self.app.settings().is_some(),
        };
        if !is_offered {
            return "-";
        }
        let vault = self.app.vault();
        let disconnected =
            (self.app.state).update(cx, |state, cx| state.disconnect_sync_for(&vault, cx));
        if disconnected.is_err() {
            return "-";
        }
        self.wants_a_copy = false;
        self.keeps_one = false;
        self.left += 1;
        "disconnects"
    }

    fn edits(&mut self, cx: &mut TestAppContext) -> &'static str {
        if !self.is_open(cx) {
            return "-";
        }
        self.app.edit(cx);
        self.edits += 1;
        "edits"
    }

    /// Another Mac changes the file that the vault syncs with, as far as the
    /// settings say.
    fn another_mac_edits(&mut self) -> &'static str {
        let settings = self.app.settings();
        let is_icloud = |it: &SyncConfig| it.provider == SyncProvider::ICloudDrive;
        let Some(file) = settings.filter(is_icloud).map(|it| it.remote_url) else {
            return "-";
        };
        let file = PathBuf::from(file);
        if !file.exists() {
            return "-";
        }
        let name = format!("Theirs {}", self.theirs.len());
        self.app.another_mac_adds(&name, &file);
        self.theirs.push((file, name));
        "another Mac edits"
    }

    /// Another Mac is there before the first sync, and somebody cancels while that
    /// brings the change here. The moment is short, so nobody waits for chance.
    fn cancels_during_the_merge(&mut self, steps: usize, cx: &mut TestAppContext) -> &'static str {
        if self.app.service.is_none() {
            return "-";
        }
        while self.app.page(cx) == Page::Making && cx.executor().tick() {}
        if self.app.page(cx) != Page::Syncing || self.another_mac_edits() == "-" {
            return "makes the copy";
        }
        for _ in 0..steps {
            cx.executor().tick();
            self.listens(cx);
        }
        self.closes_the_window(cx);
        // An edit would come before the cleanup, and that would see it.
        cx.run_until_parked();
        "cancels during the merge"
    }

    /// Whoever asks for something right after that comes before the settings are
    /// read.
    fn locks_and_unlocks_at_once(&mut self, cx: &mut TestAppContext) -> &'static str {
        if !self.is_open(cx) {
            return "-";
        }
        self.locks(cx);
        self.unlocks(cx);
        "locks and unlocks at once"
    }

    /// Only while it is locked: an open vault still has the token.
    fn deletes_the_sign_in(&mut self, cx: &mut TestAppContext) -> &'static str {
        let mut entries = self.app.keychain.entries();
        if self.is_open(cx) || self.app.settings().is_none() || entries.len() != 1 {
            return "-";
        }
        self.deleted = entries.pop();
        let name = &self.deleted.as_ref().expect("it was there").0;
        self.app.keychain.forget(name);
        "deletes the sign-in"
    }

    /// Whoever has deleted it signs in again.
    fn signs_in_again(&mut self, cx: &mut TestAppContext) {
        let Some((name, token)) = self.deleted.take() else {
            return;
        };
        if self.app.settings().is_some() && self.app.keychain.entries().is_empty() {
            self.app.keychain.put(&name, &token);
            self.app.lock(cx);
            self.unlocks(cx);
            cx.run_until_parked();
        }
    }

    fn has_a_cloud(&mut self, is_there: bool, _: &mut TestAppContext) -> &'static str {
        let mode = if is_there { 0o700 } else { 0 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(self.app.in_drive(""), mode).unwrap();
        self.app
            .microsoft
            .receives
            .set(if is_there { 201 } else { 507 });
        match is_there {
            true => "the cloud is there",
            false => "the cloud is gone",
        }
    }

    /// The words about a copy come one task after its end. Nobody is so quick
    /// that they ask for the next one in between, and they do come.
    fn hears_the_last_words(&mut self, cx: &mut TestAppContext) {
        self.listens(cx);
        let is_over = (self.app.state).read_with(cx, |state, _| !state.has_a_copy_for_test());
        if self.wants_a_copy && is_over && self.app.settings().is_none() {
            cx.run_until_parked();
            self.listens(cx);
            assert!(!self.wants_a_copy, "nobody says it: {:?}", self.done);
        }
    }

    /// Whoever hears that there is no copy does not wait for one.
    fn listens(&mut self, cx: &mut TestAppContext) {
        let notice = self.notices.take().join(" ");
        let dialog = self
            .app
            .state
            .read_with(cx, |state, _| match state.connect_flow() {
                Some(ConnectFlow::Failed(why)) if self.asked_in == Some(Place::Dialog) => {
                    why.clone()
                }
                _ => String::new(),
            });
        let has_a_page_for_it = self.asked_in == Some(Place::Window)
            && self.app.service.is_some()
            && !matches!(
                self.app.page(cx),
                Page::Making | Page::Syncing | Page::Done | Page::Late | Page::NotSignedIn
            );
        let was_locked = self.was_locked_since
            && self.asked_in.is_some()
            && notice.contains("FerrisPass was locked before");
        // A second one that nobody makes has "was not copied" in it as well.
        let is_about_another = notice.contains("already exists for this local vault");
        let no = "was not copied";
        let says_no = notice.contains(no) && !is_about_another || dialog.contains(no);
        if has_a_page_for_it || was_locked || says_no {
            self.wants_a_copy = false;
        }
        self.left += notice.matches("/drive/FerrisPass/").count();
        if notice.contains("stays connected") {
            self.keeps_one = true;
        }
        if !notice.is_empty() {
            self.done.push("(is told)");
        }
    }

    fn waits_until_everything_is_over(&mut self, cx: &mut TestAppContext) {
        self.has_a_cloud(true, cx);
        for _ in 0..2 {
            cx.run_until_parked();
            self.listens(cx);
            let is_open = self.is_open(cx);
            let never_begins = self.app.state.read_with(cx, |state, _| {
                let is_idle = matches!(state.sync_status(), SyncStatus::Idle);
                is_open && state.has_a_copy_for_test() && is_idle
            });
            assert!(!never_begins, "no first sync: {:?}", self.done);
            self.unlocks(cx);
        }
        self.signs_in_again(cx);
        // "Try again", and what the timer does as soon as no dialog is open.
        self.app.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        self.app.state.update(cx, AppState::retry_sync_restore);
        cx.run_until_parked();
        self.app.state.update(cx, AppState::auto_sync_all);
        cx.run_until_parked();
        self.listens(cx);
    }

    fn looks(mut self, cx: &mut TestAppContext) {
        let settings = self.app.settings();
        let says = format!("{:?}", self.done);
        let has_one = self.wants_a_copy || self.keeps_one;
        assert_eq!(settings.is_some(), has_one, "{says}");
        self.is_in_step(cx, &says);
        // The open vault goes where the settings say.
        self.edits(cx);
        cx.run_until_parked();
        self.is_in_step(cx, &says);
        if self.app.service.is_some() {
            let page = self.app.page(cx);
            assert!(!matches!(page, Page::Making | Page::Syncing), "{says}");
        }
        self.app.end();
    }

    fn is_in_step(&self, cx: &mut TestAppContext, says: &str) {
        let settings = self.app.settings();
        let status = self.app.state.read_with(cx, |state, _| {
            assert!(!state.has_a_copy_for_test(), "{says}");
            let status = format!("{:?}", state.sync_status_for_test(&self.app.vault()));
            let name = status.split([' ', '(']).next();
            name.unwrap_or_default().to_owned()
        });
        let expected = ["Disconnected", "Synced"][usize::from(settings.is_some())];
        assert_eq!(status, expected, "{says}");

        // Nobody deletes or replaces a file with a change of another Mac, and
        // whoever syncs with it has that change.
        let copy = settings.as_ref().map(|settings| &*settings.remote_url);
        for (file, name) in &self.theirs {
            assert!(file.exists(), "their file is gone: {says}");
            assert!(folders_in(file).contains(name), "not there: {says}");
            if copy.map(Path::new) == Some(file) {
                assert!(folders_in(&self.app.vault()).contains(name), "{says}");
            }
        }
        let folders = |file: &Path| {
            let folders = folders_in(file).into_iter();
            folders.filter(|name| !name.starts_with("Theirs")).count()
        };
        assert_eq!(folders(&self.app.vault()), self.edits, "{says}");
        let there = fs::read_dir(self.app.in_drive("")).unwrap().count();
        let mut is_its_own = 0;
        if let Some(settings) = settings {
            let has_everything = match settings.provider {
                SyncProvider::ICloudDrive => {
                    is_its_own = 1;
                    // Not the bytes: a merge writes the same vault once more.
                    folders(Path::new(&settings.remote_url)) == self.edits
                }
                SyncProvider::SharePoint => self.app.is_in_step(),
            };
            assert!(has_everything, "an edit is missing there: {says}");
        }
        assert!(there <= self.left + is_its_own, "{there}: {says}");
    }
}
