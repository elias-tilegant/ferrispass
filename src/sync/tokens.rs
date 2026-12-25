//! The sign-ins to Microsoft in the login keychain of macOS. A thin wrapper
//! around the `keyring` crate.
//!
//! - service = `"ferrispass-sync"` (constant)
//! - account = the id of the Microsoft account, or its address. Which entry
//!   belongs to which vault is up to `sign_in`.
//! - secret  = the OAuth refresh token (opaque string, ~1-4 KB)
//!
//! Access tokens are *not* stored here; they live in memory inside
//! `SyncBinding` and are short-lived (~1 h) anyway.
//!
//! The keychain has no compare-and-set, and an entry and the settings of a
//! vault have to change together. So whoever calls this holds the lock over the
//! sync state (`lock::held`) for all of it. That keeps out the other threads of
//! this process as well as the command line.

use keyring::Entry;
use thiserror::Error;

const SERVICE: &str = "ferrispass-sync";

#[derive(Debug, Error)]
pub enum TokenError {
    #[error("keychain error: {0}")]
    Backend(#[from] keyring::Error),

    #[error("macOS did not delete the sign-in from the login keychain")]
    StillThere,
}

/// The refresh token under this name. `Ok(None)` if there is no such entry.
pub(super) fn load_unlocked(name: &str) -> Result<Option<String>, TokenError> {
    #[cfg(test)]
    if let Some(keychain) = fake::instead() {
        return keychain.read(name);
    }
    let entry = Entry::new(SERVICE, name)?;
    match entry.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Writes the refresh token, over any there was.
pub(super) fn store_unlocked(name: &str, refresh_token: &str) -> Result<(), TokenError> {
    #[cfg(test)]
    if let Some(keychain) = fake::instead() {
        return keychain.write(name, refresh_token);
    }
    let entry = Entry::new(SERVICE, name)?;
    entry.set_password(refresh_token)?;
    Ok(())
}

/// Removes the entry, if there is one.
///
/// It looks again afterwards: `keyring` does not pass on what macOS says about
/// a deletion, so one that was refused looks as if it had worked.
pub(super) fn delete_unlocked(name: &str) -> Result<(), TokenError> {
    remove(name)?;
    if is_there(name)? {
        return Err(TokenError::StillThere);
    }
    Ok(())
}

fn remove(name: &str) -> Result<(), TokenError> {
    #[cfg(test)]
    if let Some(keychain) = fake::instead() {
        return keychain.remove(name);
    }
    let entry = Entry::new(SERVICE, name)?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Whether there is an entry. It asks for the attributes and not for the
/// secret, so macOS has no reason to ask for a permission.
fn is_there(name: &str) -> Result<bool, TokenError> {
    #[cfg(test)]
    if let Some(keychain) = fake::instead() {
        return Ok(keychain.is_there(name));
    }
    #[cfg(target_os = "macos")]
    {
        use security_framework::item::{ItemClass, ItemSearchOptions};
        use security_framework::os::macos::keychain::{SecKeychain, SecPreferencesDomain};

        const NOT_FOUND: i32 = -25300;
        let failed = |error| keyring::Error::PlatformFailure(Box::new(error));
        // The one that `keyring` uses.
        let keychain =
            SecKeychain::default_for_domain(SecPreferencesDomain::User).map_err(failed)?;
        let found = ItemSearchOptions::new()
            .keychains(&[keychain])
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .account(name)
            .load_attributes(true)
            .search();
        match found {
            Ok(found) => Ok(!found.is_empty()),
            Err(error) if error.code() == NOT_FOUND => Ok(false),
            Err(error) => Err(failed(error).into()),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = name;
        Ok(false)
    }
}

/// A keychain for the tests, one for each thread. Without one a test that
/// gets here fails, and does not touch the keychain of the person who runs it.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, HashMap};
    use std::rc::Rc;

    use super::TokenError;

    /// What macOS does with one entry instead of what it was asked for.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Odd {
        /// Somebody pressed "Deny" when macOS asked.
        Refuses,
        /// It says that the entry is deleted, and it is not.
        Keeps,
    }

    #[derive(Default)]
    pub struct Keychain {
        tokens: RefCell<BTreeMap<String, String>>,
        odd: RefCell<HashMap<String, Odd>>,
        /// Nothing in it can be read or changed.
        is_denied: bool,
        /// How often a secret was read. macOS can ask for each of them.
        reads: Cell<usize>,
        /// Happens once, while macOS is asked to store something.
        meanwhile: RefCell<Option<Box<dyn FnOnce()>>>,
    }

    thread_local! {
        static HERE: RefCell<Option<Option<Rc<Keychain>>>> = const { RefCell::new(None) };
    }

    /// An empty keychain for this test.
    pub fn empty() -> Rc<Keychain> {
        put(Keychain::default())
    }

    /// One that gives nothing away and takes nothing.
    pub fn denied() -> Rc<Keychain> {
        put(Keychain {
            is_denied: true,
            ..Keychain::default()
        })
    }

    fn put(keychain: Keychain) -> Rc<Keychain> {
        let keychain = Rc::new(keychain);
        HERE.set(Some(Some(keychain.clone())));
        keychain
    }

    /// For the one test that is only run by hand.
    pub(super) fn use_the_real_one() {
        HERE.set(Some(None));
    }

    pub(super) fn instead() -> Option<Rc<Keychain>> {
        HERE.with_borrow(Clone::clone)
            .expect("a test must not reach the keychain")
    }

    impl Keychain {
        /// What the test finds or puts there, whatever is odd about it.
        pub fn entries(&self) -> Vec<(String, String)> {
            self.tokens.borrow().clone().into_iter().collect()
        }

        pub fn put(&self, name: &str, token: &str) {
            (self.tokens.borrow_mut()).insert(name.to_owned(), token.to_owned());
        }

        /// Somebody deletes it in the app Keychain Access.
        pub fn forget(&self, name: &str) {
            self.tokens.borrow_mut().remove(name);
        }

        /// Until the next word about this entry.
        pub fn set_odd(&self, name: &str, odd: Option<Odd>) {
            let mut all = self.odd.borrow_mut();
            match odd {
                Some(odd) => all.insert(name.to_owned(), odd),
                None => all.remove(name),
            };
        }

        pub fn reads(&self) -> usize {
            self.reads.get()
        }

        pub fn read(&self, name: &str) -> Result<Option<String>, TokenError> {
            self.reads.set(self.reads.get() + 1);
            if self.is_denied {
                return Err(denial());
            }
            Ok(self.tokens.borrow().get(name).cloned())
        }

        pub fn before_it_answers(&self, meanwhile: impl FnOnce() + 'static) {
            self.meanwhile.replace(Some(Box::new(meanwhile)));
        }

        pub(super) fn write(&self, name: &str, token: &str) -> Result<(), TokenError> {
            if let Some(meanwhile) = self.meanwhile.take() {
                meanwhile();
            }
            self.changes(name)?;
            self.put(name, token);
            Ok(())
        }

        pub(super) fn remove(&self, name: &str) -> Result<(), TokenError> {
            self.changes(name)?;
            if self.odd.borrow().get(name) != Some(&Odd::Keeps) {
                self.tokens.borrow_mut().remove(name);
            }
            Ok(())
        }

        pub(super) fn is_there(&self, name: &str) -> bool {
            self.tokens.borrow().contains_key(name)
        }

        fn changes(&self, name: &str) -> Result<(), TokenError> {
            let refuses = self.odd.borrow().get(name) == Some(&Odd::Refuses);
            if self.is_denied || refuses {
                return Err(denial());
            }
            Ok(())
        }
    }

    fn denial() -> TokenError {
        let denied = Box::new(std::io::Error::other("denied"));
        keyring::Error::NoStorageAccess(denied).into()
    }
}

#[cfg(test)]
mod tests {
    //! Against a keychain of the test. The last one takes the real one of
    //! macOS and is run by hand:
    //!
    //! ```sh
    //! cargo test --lib sync::tokens -- --ignored
    //! ```

    use super::*;

    #[test]
    #[should_panic(expected = "a test must not reach the keychain")]
    fn a_test_does_not_get_to_the_real_keychain() {
        let _ = load_unlocked("somebody@ferrispass.invalid");
    }

    #[test]
    fn a_token_is_stored_replaced_and_removed() {
        fake::empty();
        round_trip("round-trip@ferrispass.invalid");
    }

    /// `keyring` reports a deletion that macOS refused as one that worked.
    /// Looking again reads no secret, or macOS could ask a second time.
    #[test]
    fn an_entry_that_is_still_there_was_not_deleted() {
        let keychain = fake::empty();
        let name = "stays@ferrispass.invalid";
        store_unlocked(name, "token").unwrap();
        keychain.set_odd(name, Some(fake::Odd::Keeps));
        assert!(matches!(delete_unlocked(name), Err(TokenError::StillThere)));
        keychain.set_odd(name, None);
        delete_unlocked(name).unwrap();
        assert_eq!(keychain.reads(), 0);
        assert_eq!(load_unlocked(name).unwrap(), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "touches real macOS Keychain - run explicitly with --ignored"]
    fn the_real_keychain_does_the_same() {
        fake::use_the_real_one();
        round_trip(&format!("test-{}@ferrispass.invalid", std::process::id()));
    }

    fn round_trip(name: &str) {
        let token = "abc123-refresh-token";

        // Pre-clean in case a prior run left state behind.
        let _ = delete_unlocked(name);
        assert_eq!(load_unlocked(name).unwrap(), None);
        assert!(!is_there(name).unwrap());

        store_unlocked(name, token).unwrap();
        assert_eq!(load_unlocked(name).unwrap().as_deref(), Some(token));
        assert!(is_there(name).unwrap());

        // Overwrite must replace, not append.
        store_unlocked(name, "rotated").unwrap();
        assert_eq!(load_unlocked(name).unwrap().as_deref(), Some("rotated"));

        delete_unlocked(name).unwrap();
        assert_eq!(load_unlocked(name).unwrap(), None);

        // Second delete must be a no-op (idempotent - Disconnect retries).
        delete_unlocked(name).unwrap();
    }
}
