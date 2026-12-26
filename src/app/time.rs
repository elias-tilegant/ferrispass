//! The clock that goes on while the Mac sleeps.

use std::time::SystemTime;

/// The time of day, for a span that has to count the hours the Mac sleeps.
/// `Instant` stands still during those on macOS. Tests move this clock
/// forward instead of waiting.
pub(crate) fn wall_clock() -> SystemTime {
    #[cfg(test)]
    {
        SystemTime::now() + wall_clock_for_test::ahead()
    }
    #[cfg(not(test))]
    {
        SystemTime::now()
    }
}

/// How far a test moved [`wall_clock`] forward, on its own thread.
#[cfg(test)]
pub(crate) mod wall_clock_for_test {
    use std::cell::Cell;
    use std::time::Duration;

    thread_local! {
        static AHEAD: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    pub(super) fn ahead() -> Duration {
        AHEAD.with(Cell::get)
    }

    pub(crate) fn move_forward(by: Duration) {
        AHEAD.with(|ahead| ahead.set(ahead.get() + by));
    }

    /// Back to the system's time.
    pub(crate) fn reset() {
        AHEAD.with(|ahead| ahead.set(Duration::ZERO));
    }
}
