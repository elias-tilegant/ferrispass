//! Edits, password changes, locks, a file that comes and goes and a keychain
//! that refuses, in any order and with saves on their way in between.

use super::*;

/// Numbers that look random and are the same in every run.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(super) fn roll(&mut self, sides: u64) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)) % sides
    }
}

struct Run {
    app: Bench,
    file: File,
    /// Every password the vault may have, the last one asked for at the end.
    asked: Vec<String>,
    /// The one the file had when the last change was asked for.
    before: String,
    username: String,
    broken: bool,
    /// The keychain refused to give up an old password, and it was said.
    keeps_an_old_one: bool,
}

impl Run {
    fn listen(&mut self, cx: &TestAppContext) {
        let touch_id = TouchIdAfterwards::KeepsTheOld;
        let result = self.app.result(&self.file, cx);
        self.keeps_an_old_one |= result == Some(PasswordChange::Done { touch_id });
    }

    /// The password that opens the file, and it is the only one.
    fn password(&self) -> String {
        let mut fits = self
            .asked
            .iter()
            .filter(|password| self.file.opened_with(password).is_some());
        let password = fits.next().expect("one of them opens it").clone();
        assert_eq!(fits.next(), None);
        password
    }

    fn is_unlocked(&self, cx: &TestAppContext) -> bool {
        self.app
            .state
            .read_with(cx, |state, _| state.is_unlocked_path(&self.file.path))
    }

    fn mend(&mut self) {
        if std::mem::take(&mut self.broken) {
            self.file.mend();
        }
    }

    /// Everything that was started has ended, and the file can be written.
    fn check(&mut self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.mend();
        self.app
            .state
            .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
        cx.run_until_parked();
        assert!(self.app.is_settled(cx), "something still waits");
        assert_eq!(leftovers(self.app.folder.path()), Vec::<String>::new());

        let password = self.password();
        assert_eq!(self.file.username(&password).as_ref(), Some(&self.username));
        let last = self.asked.last().expect("there is one");
        let result = self.app.result(&self.file, cx);
        match result {
            Some(PasswordChange::Done { .. }) => assert_eq!(&password, last),
            Some(PasswordChange::Failed(_)) => assert_eq!(password, self.before),
            Some(PasswordChange::Running) => panic!("nothing is running"),
            None => {}
        }
        if self.is_unlocked(cx) {
            assert!(self.app.session_has(&self.file, &password, cx));
        }
        self.listen(cx);
        let keeps_an_old_one = std::mem::take(&mut self.keeps_an_old_one);
        match self.app.in_the_keychain(&self.file, cx) {
            Some(kept) if !keeps_an_old_one => assert_eq!(kept, password),
            Some(_) => {
                let (state, path) = (self.app.state.clone(), self.file.path.clone());
                let forget = |cx: &mut TestAppContext| {
                    state.update(cx, |state, cx| state.forget_biometric(&path, cx))
                };
                assert!(forget(cx) || forget(cx), "the second try works");
            }
            None => assert_eq!(self.app.keychain.entry_count(), 0),
        }
        // From here on the result speaks of what is over.
        self.before = password;
        let (state, path) = (self.app.state.clone(), self.file.path.clone());
        state.update(cx, |state, cx| state.dismiss_password_change(&path, cx));
    }

    fn step(&mut self, dice: &mut Dice, cx: &mut TestAppContext) {
        self.listen(cx);
        match dice.roll(12) {
            0 | 1 if self.is_unlocked(cx) => {
                self.username = format!("user {}", dice.roll(1_000_000));
                let username = self.username.clone();
                self.app.start_edit(&self.file, &username, cx);
            }
            2..=4 if self.is_unlocked(cx) => {
                let current = self
                    .asked
                    .iter()
                    .find(|password| self.app.session_has(&self.file, password, cx))
                    .expect("one of them is its password")
                    .clone();
                let new = format!("password {}", self.asked.len());
                match self.app.start(&self.file, &current, &new, cx) {
                    Ok(()) => {
                        self.before = current;
                        self.asked.push(new);
                    }
                    Err(refused) => assert_eq!(refused, PasswordRefused::Running),
                }
            }
            5 if self.is_unlocked(cx) => {
                let wrong = self.app.start(&self.file, "never", "used", cx);
                assert!(matches!(
                    wrong,
                    Err(PasswordRefused::WrongPassword | PasswordRefused::Running)
                ));
            }
            6 if !self.broken => {
                self.broken = true;
                self.file.break_it();
            }
            7 => self.mend(),
            8 => {
                let _ = self.app.lock(cx);
            }
            9 => {
                self.check(cx);
                if !self.is_unlocked(cx) {
                    let password = self.password();
                    self.app.unlock(&self.file, &password, cx);
                }
                if self.app.in_the_keychain(&self.file, cx).is_none() && dice.roll(2) == 0 {
                    let password = self.password();
                    self.app.use_touch_id(&self.file, &password, cx);
                }
            }
            10 => {
                let refusal = BiometricError::AuthFailed;
                if dice.roll(2) == 0 {
                    self.app.keychain.fail_next_enroll(refusal);
                } else if self.app.in_the_keychain(&self.file, cx).is_some() {
                    self.app.keychain.fail_next_enroll(refusal.clone());
                    self.app.keychain.fail_next_forget(refusal);
                }
            }
            _ => {
                for _ in 0..dice.roll(6) {
                    cx.executor().tick();
                }
            }
        }
    }
}

#[gpui::test]
fn the_file_the_vault_and_the_keychain_always_agree(cx: &mut TestAppContext) {
    for seed in 0..40 {
        let app = bench(cx);
        let file = app.open("personal.kdbx", cx);
        let mut run = Run {
            app,
            file,
            asked: vec![OLD.to_string()],
            before: OLD.to_string(),
            username: "before".to_string(),
            broken: false,
            keeps_an_old_one: false,
        };
        let mut dice = Dice::new(seed);
        for _ in 0..40 {
            run.step(&mut dice, cx);
        }
        run.check(cx);
    }
}
