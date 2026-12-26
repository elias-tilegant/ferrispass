//! A cloud in memory, for tests that let a sync go all the way.
//!
//! It stands where the calls to iCloud Drive are, and belongs to one test
//! thread. Without it a sync in a test ends at a bookmark that is none.

use std::cell::RefCell;
use std::path::PathBuf;

use super::icloud::{ICloudError, ICloudRead, revision};

struct Held {
    copy: Vec<u8>,
    online: bool,
    meanwhile: Option<Box<dyn FnOnce()>>,
    asked: usize,
}

thread_local! {
    static CLOUD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// The cloud of this test. It goes when this goes.
pub(crate) struct TestCloud(());

impl TestCloud {
    /// One that has `copy`, and is online.
    pub(crate) fn with(copy: Vec<u8>) -> Self {
        let before = CLOUD.replace(Some(Held {
            copy,
            online: true,
            meanwhile: None,
            asked: 0,
        }));
        assert!(before.is_none(), "one cloud for each test");
        Self(())
    }

    pub(crate) fn copy(&self) -> Vec<u8> {
        self.held(|held| held.copy.clone())
    }

    /// Another device has written `copy`.
    pub(crate) fn put(&self, copy: Vec<u8>) {
        self.held(|held| held.copy = copy);
    }

    pub(crate) fn go_online(&self, online: bool) {
        self.held(|held| held.online = online);
    }

    /// How often somebody has read the copy or wanted to write it.
    pub(crate) fn asked(&self) -> usize {
        self.held(|held| held.asked)
    }

    /// Runs `meanwhile` while the next one who asks for the copy or makes it waits
    /// for the answer.
    pub(crate) fn before_it_answers(&self, meanwhile: impl FnOnce() + 'static) {
        self.held(|held| held.meanwhile = Some(Box::new(meanwhile)));
    }

    fn held<T>(&self, with: impl FnOnce(&mut Held) -> T) -> T {
        CLOUD.with_borrow_mut(|held| with(held.as_mut().expect("it is there")))
    }
}

impl Drop for TestCloud {
    fn drop(&mut self) {
        CLOUD.set(None);
    }
}

fn answer(held: &Held) -> Result<ICloudRead, ICloudError> {
    if !held.online {
        return Err(ICloudError::Coordination("offline".into()));
    }
    Ok(ICloudRead {
        path: PathBuf::from("/nowhere/personal.kdbx"),
        revision: revision(&held.copy),
        bytes: held.copy.clone(),
        refreshed_bookmark: "not a bookmark".into(),
        new_folder: None,
    })
}

/// What [`super::icloud::read`] answers in a test with a cloud.
pub(super) fn read() -> Option<Result<ICloudRead, ICloudError>> {
    run_meanwhile();
    CLOUD.with_borrow_mut(|held| {
        let held = held.as_mut()?;
        held.asked += 1;
        Some(answer(held))
    })
}

fn run_meanwhile() {
    let meanwhile = CLOUD.with_borrow_mut(|held| held.as_mut()?.meanwhile.take());
    if let Some(meanwhile) = meanwhile {
        meanwhile();
    }
}

/// What [`super::icloud::publish`] does in a test with a cloud.
pub(super) fn publish(expected: &str, bytes: &[u8]) -> Option<Result<ICloudRead, ICloudError>> {
    CLOUD.with_borrow_mut(|held| {
        let held = held.as_mut()?;
        held.asked += 1;
        if held.online {
            if revision(&held.copy) != expected {
                return Some(Err(ICloudError::Conflict));
            }
            held.copy = bytes.to_vec();
        }
        Some(answer(held))
    })
}

/// What [`super::icloud::take_back`] does in a test with a cloud.
pub(super) fn take_back(expected: &str) -> Option<Result<(), ICloudError>> {
    CLOUD.with_borrow_mut(|held| {
        let held = held.as_mut()?;
        held.asked += 1;
        Some(
            answer(held).and_then(|there| match there.revision == expected {
                true => {
                    held.copy.clear();
                    Ok(())
                }
                false => Err(ICloudError::Conflict),
            }),
        )
    })
}

/// What [`super::icloud::create_remote`] does in a test with a cloud.
pub(super) fn create(bytes: &[u8]) -> Option<Result<ICloudRead, ICloudError>> {
    run_meanwhile();
    CLOUD.with_borrow_mut(|held| {
        let held = held.as_mut()?;
        held.asked += 1;
        if held.online {
            held.copy = bytes.to_vec();
        }
        Some(answer(held))
    })
}
