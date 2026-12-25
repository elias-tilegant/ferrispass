//! What the window shows beside the vault. Most of it is the old window's, and
//! `new_window_tests` says that the new one draws none of that.

pub mod about;
pub mod add_entry;
pub mod add_group;
pub mod add_vault;
pub mod conflict;
pub mod connect;
pub mod entry_question;
pub mod lock_waits;
pub mod not_saved;
pub mod settings;
pub mod sync_settings;
pub mod unlock;
pub mod vault;
pub mod vault_switcher;
pub mod welcome;
pub mod whats_new;

/// Which screens of the old window were drawn.
#[cfg(test)]
pub(crate) mod drawn {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    thread_local! {
        static DRAWN: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
    }

    pub(crate) fn note(screen: &'static str) {
        DRAWN.with_borrow_mut(|drawn| drawn.insert(screen));
    }

    pub(crate) fn take() -> BTreeSet<&'static str> {
        DRAWN.take()
    }
}
