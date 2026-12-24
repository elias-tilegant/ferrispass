//! Taking an entry to another place with the mouse: from its row in the list
//! to a folder in the sidebar, to the vault itself, or to the trash.
//!
//! It is the short way for whoever sees both. "Move to folder" does the same
//! from the keyboard and for VoiceOver. A production system goes along like
//! any other entry: moving one signs in nowhere.
//!
//! While something is carried, a folded folder unfolds once the pointer rests
//! on it, and the places scroll when it comes near their end. Both are over
//! with the drag. The vault keeps which folders are unfolded, and it is not
//! told of these.

use std::time::Duration;

use gpui::{
    App, Bounds, Context, Entity, Pixels, SharedString, Subscription, Task, WeakEntity, Window,
};

use super::MainView;
use crate::ui::ds::components::main_window::{Carried, CarriedCard, PlaceRow};
use crate::ui::vm::main::{EndSign, EntryKey, Goal, SidebarRow};

/// How long the pointer rests on a folded folder before it unfolds.
const UNFOLDS_AFTER: Duration = Duration::from_millis(600);

/// How near the pointer comes to the end of the places before they scroll, in
/// pixels, and how often and how far they do then.
const NEAR_THE_END: f32 = 28.;
const SCROLLS_EVERY: Duration = Duration::from_millis(16);
const SCROLLS_BY: f32 = 6.;

/// What goes on while somebody carries an entry.
pub(super) struct Carrying {
    card: WeakEntity<CarriedCard>,
    /// The folded folder the pointer rests on, until it unfolds, and where
    /// that is.
    rests_on: Option<(SharedString, Bounds<Pixels>, Task<()>)>,
    scrolls: Option<Task<()>>,
    /// GPUI lets go of the card when the drag is over.
    _until: Subscription,
}

impl MainView {
    /// Whether the row of `key` can be taken somewhere. Without the sidebar
    /// there is no place to take it to.
    pub(super) fn can_carry(&self, key: &EntryKey) -> bool {
        self.has_sidebar() && self.vm.folder_of(key).is_some()
    }

    pub(super) fn begins_to_carry(
        &mut self,
        card: &Entity<CarriedCard>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pressed) = self.pressed_at {
            card.update(cx, |card, _| card.began_at(pressed, window));
        }
        self.carrying = Some(Carrying {
            card: card.downgrade(),
            rests_on: None,
            scrolls: None,
            _until: cx.observe_release_in(card, window, |view, _, window, cx| {
                view.puts_down(window, cx);
            }),
        });
    }

    /// The drag is over, wherever it ended.
    fn puts_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.carrying = None;
        if self.vm.fold_back() {
            self.settle(window, cx);
        }
    }

    /// The rows of the sidebar are others now. What the pointer rests on is
    /// known with its next move.
    pub(super) fn rests_on_nothing(&mut self) {
        if let Some(carrying) = &mut self.carrying {
            carrying.rests_on = None;
        }
    }

    /// Something is over the row of a folded folder with these edges.
    fn is_over_a_folder(
        &mut self,
        folder: &SharedString,
        row: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // GPUI tells of a row that is scrolled out as well.
        let shows = self.sidebar_pane.read(cx).scroll_area();
        let Some(carrying) = &mut self.carrying else {
            return;
        };
        let rests = matches!(&carrying.rests_on, Some((on, _, _)) if on == folder);
        if rests || !shows.contains(&window.mouse_position()) {
            return;
        }
        let folder = folder.clone();
        let unfolds = cx.spawn_in(window, {
            let folder = folder.clone();
            async move |view, cx| {
                cx.background_executor().timer(UNFOLDS_AFTER).await;
                let _ = view.update_in(cx, |view, window, cx| {
                    view.rests_on_nothing();
                    view.vm.unfold_for_a_drag(folder);
                    view.settle(window, cx);
                });
            }
        });
        carrying.rests_on = Some((folder, row, unfolds));
    }

    /// The pointer moved with something, over the sidebar or anywhere else.
    /// Near the end of the places that show, they scroll, for as long as it
    /// stays there.
    pub(super) fn goes_on_with_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let near = self.sidebar_pane.read(cx).scrolls_by(window, NEAR_THE_END);
        let Some(carrying) = &mut self.carrying else {
            return;
        };
        if let Some(card) = carrying.card.upgrade() {
            card.read(cx).goes_on(window);
        }
        // It went off the folder it rested on.
        let at = window.mouse_position();
        carrying.rests_on.take_if(|(_, row, _)| !row.contains(&at));
        if near.is_none() || carrying.scrolls.is_some() {
            return;
        }
        carrying.scrolls = Some(cx.spawn_in(window, async move |view, cx| {
            loop {
                let goes_on = view.update_in(cx, |view, window, cx| {
                    let scrolled = view.sidebar_pane.update(cx, |pane, cx| {
                        let down = pane.scrolls_by(window, NEAR_THE_END)?;
                        pane.scroll_a_bit(if down { SCROLLS_BY } else { -SCROLLS_BY });
                        cx.notify();
                        Some(())
                    });
                    if scrolled.is_some() {
                        view.rests_on_nothing();
                    } else if let Some(carrying) = &mut view.carrying {
                        carrying.scrolls = None;
                    }
                    scrolled.is_some()
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(SCROLLS_EVERY).await;
            }
        }));
    }

    /// Puts the entry where it was let go. ⌘Z takes it back.
    pub(super) fn put(
        &mut self,
        key: &EntryKey,
        goal: &Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.means_the_places(window, cx) || !self.vm.goes_to(key, goal) {
            return;
        }
        let Some(from) = self.vm.folder_of(key) else {
            return;
        };
        self.acted(window, cx);
        match goal {
            Goal::Folder(to) => {
                let done = self
                    .state
                    .update(cx, |state, cx| state.move_entry(key.as_str(), to, cx));
                match done {
                    Ok(()) => {
                        let now = cx.background_executor().now();
                        self.vm.was_moved(key, from, to.clone(), now);
                        self.can_be_taken_back(window, cx);
                        self.leave_the_page(window, cx);
                    }
                    Err(error) => self.failed(&error, cx),
                }
            }
            Goal::Trash => self.put_into_the_trash(key, window, cx),
        }
    }
}

/// Makes the row of a place take what can go there.
pub(super) fn takes(
    drawn: PlaceRow,
    row: &SidebarRow,
    main: &MainView,
    this: &WeakEntity<MainView>,
) -> PlaceRow {
    let Some(goal) = main.vm.goal_of(&row.item) else {
        return drawn;
    };
    let folded = match &goal {
        Goal::Folder(folder) if row.end == Some(EndSign::Folded) => Some(folder.clone()),
        _ => None,
    };
    let (asks, drops, rests) = (this.clone(), this.clone(), this.clone());
    let can = {
        let goal = goal.clone();
        move |carried: &Carried, cx: &App| {
            let main = asks.upgrade().filter(|_| carried.is_on_its_way());
            main.is_some_and(|main| {
                let main = main.read(cx);
                let key = main.vm.key_of(carried.entry());
                key.is_some_and(|key| main.vm.goes_to(&key, &goal))
            })
        }
    };
    let drawn = drawn.accepts::<Carried>(can, move |carried, window, cx| {
        let _ = drops.update(cx, |main, cx| {
            if let Some(key) = main.vm.key_of(carried.entry()) {
                main.put(&key, &goal, window, cx);
            }
        });
    });
    match folded {
        Some(folder) => drawn.under::<Carried>(move |row, window, cx| {
            let _ = rests.update(cx, |main, cx| {
                main.is_over_a_folder(&folder, row, window, cx);
            });
        }),
        None => drawn,
    }
}
