//! The time a change of the vault is given.

use chrono::NaiveDateTime;

pub(super) fn now() -> NaiveDateTime {
    #[cfg(test)]
    if let Some(time) = stopped::TIME.get() {
        return time;
    }
    keepass::db::Times::now()
}

/// A clock that only goes on when the test says so, so that a run of it is the
/// same every time.
#[cfg(test)]
pub(super) mod stopped {
    use super::NaiveDateTime;
    use std::cell::Cell;

    thread_local! {
        pub(super) static TIME: Cell<Option<NaiveDateTime>> = const { Cell::new(None) };
    }

    pub(in crate::keepass::document) struct Clock;

    impl Clock {
        pub(in crate::keepass::document) fn stop() -> Self {
            TIME.set(Some(keepass::db::Times::now()));
            Self
        }

        pub(in crate::keepass::document) fn goes_on(&self, seconds: i64) {
            let time = TIME.get().expect("it was stopped");
            TIME.set(Some(time + chrono::TimeDelta::seconds(seconds)));
        }
    }

    impl Drop for Clock {
        fn drop(&mut self) {
            TIME.set(None);
        }
    }
}
