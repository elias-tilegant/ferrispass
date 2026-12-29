//! Keeps the menu bar item in step with the vaults and with the copy on the
//! clipboard.
//!
//! The clipboard service alone knows about the copy and decides what happens
//! to it. This follower looks at it once a second while a copy of ours is on
//! the clipboard, and has no timer at any other time. macOS tells nobody when
//! another app copies something, so a copy the settings say to keep needs
//! that look as well, or its level would outlive it. A look asks for the
//! change count of the clipboard and never for what is on it.
//!
//! What a look finds changes the item only when it differs from what is
//! there: the image when the level reaches its next step, the value when a
//! second has gone by. The name says that there is a copy and stays the same
//! while its time runs.

use std::time::Duration;

use chrono::Local;
use gpui::{AppContext as _, Context, Entity, Subscription, Task};

use super::compose::{MenubarState, compose};
use super::copy::OurCopy;
use super::menu::{self, Facts};
use crate::app::services::clipboard::{ClipboardEvent, ClipboardService};
use crate::app::{AppState, SyncOverview};
use crate::platform::status_item;
use crate::sync::config;
use crate::{tp, tr};

/// Between two looks at the copy.
const LOOK: Duration = Duration::from_secs(1);

pub(super) struct Follower {
    state: Entity<AppState>,
    clipboard: Entity<ClipboardService>,
    copy: OurCopy,
    /// The level and the seconds of the last look. Vaults that change in
    /// between do not redraw the level ahead of its time.
    fill: u8,
    seconds: Option<usize>,
    /// While everything is locked, what was known before the lock.
    sync: SyncOverview,
    /// What the item shows, to leave it alone while nothing changes.
    image: Option<MenubarState>,
    value: Option<usize>,
    facts: Option<Facts>,
    looks: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Follower {
    pub(super) fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let clipboard = ClipboardService::handle(cx);
        let subscriptions = [
            cx.observe(&state, |this, _, cx| this.show(cx)),
            cx.subscribe(&clipboard, |this, _, event, cx| match event {
                ClipboardEvent::Written { .. } => this.follow(cx),
                ClipboardEvent::Cleared | ClipboardEvent::Replaced => this.look(cx),
            }),
        ];
        let mut this = Self {
            state,
            clipboard,
            copy: OurCopy::None,
            fill: 0,
            seconds: None,
            sync: SyncOverview::default(),
            image: None,
            value: None,
            facts: None,
            looks: None,
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    /// Looks at the copy now and once a second from here on. The look that
    /// finds none is the last one.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.looks = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                if this.update(cx, |this, cx| this.look(cx)).is_err() {
                    break;
                }
            }
        }));
        self.look(cx);
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.copy = OurCopy::of(self.clipboard.read(cx));
        if self.copy == OurCopy::None {
            // Dropping the task cancels its timer.
            self.looks = None;
        }
        self.fill = self.copy.level(now);
        self.seconds = self.copy.seconds(now);
        self.show(cx);
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        // A different vault may still be open behind an unlock prompt.
        let unlocked = state.unlocked_count();
        let locked = unlocked == 0;
        if !locked {
            self.sync = state.sync_overview();
        }

        let image = MenubarState {
            locked,
            fill: self.fill,
            ..Default::default()
        }
        .normalized();
        let was_locked = self.image.is_some_and(|image| image.locked);
        if self.image != Some(image) {
            self.image = Some(image);
            let name = match image {
                MenubarState { locked: true, .. } => tr!("menubar.state.locked"),
                MenubarState { fill: 0, .. } => tr!("menubar.state.unlocked"),
                _ => tr!("menubar.state.copy"),
            };
            status_item::set_image(compose(image), &name);
        }

        let value = self.seconds.filter(|_| image.fill > 0);
        if self.value != value {
            self.value = value;
            let text = value.map(|left| tp!("menubar.copy.left", left));
            status_item::set_value(text.as_deref());
        }

        if locked && !was_locked {
            self.look_for_synced_vaults(cx);
        }
        self.offer_menu(unlocked, cx);
    }

    #[cfg(test)]
    pub(super) fn is_looking(&self) -> bool {
        self.looks.is_some()
    }

    fn offer_menu(&mut self, unlocked: usize, cx: &mut Context<Self>) {
        let facts = Facts {
            unlocked,
            sync: self.sync,
            copy: self.copy,
        };
        if self.facts != Some(facts) {
            self.facts = Some(facts);
            let clock = cx.background_executor().clone();
            status_item::set_menu(move || menu::build(&facts, clock.now(), Local::now()));
        }
    }

    /// While everything is locked, "Sync now" stands greyed out where one of
    /// the recent vaults syncs. Whether one does is on the disk, by the path
    /// the list of recent vaults holds anyway.
    fn look_for_synced_vaults(&mut self, cx: &mut Context<Self>) {
        let recent: Vec<_> = self
            .state
            .read(cx)
            .recents()
            .iter()
            .map(|r| r.path.clone())
            .collect();
        if recent.is_empty() {
            return;
        }
        let found = cx
            .background_spawn(async move { recent.iter().any(|path| config::is_on_record(path)) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                if found && this.state.read(cx).unlocked_count() == 0 {
                    this.sync.syncs = true;
                    this.offer_menu(0, cx);
                }
            });
        })
        .detach();
    }
}
