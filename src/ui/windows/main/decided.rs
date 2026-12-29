//! "All decided" in "Differences": the page that says that every answer is in
//! the file, and what leads on from there. Whoever wanted to edit an entry and
//! had to decide first is led to the form in its place.
//!
//! What it says is worked out in `ui::vm::main::differences`.

use gpui::{
    AnyElement, ClickEvent, Context, IntoElement as _, ParentElement as _, ScrollHandle,
    SharedString, Styled as _, WeakEntity, Window, div, prelude::FluentBuilder as _,
};

use super::differences::Press;
use super::edit::Begin;
use super::{MainView, on};
use crate::app::OpenVaultId;
use crate::app::differences::Then;
use crate::keepass::EntryField;
use crate::keepass::merge::question::Thing;
use crate::tr;
use crate::ui::ds::components::main_window::{Announcement, EntryColumn, EntryShape, MainAction};
use crate::ui::ds::components::security::{PageHead, SideNote};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::{Apart, EntryKey, Place};

/// The page, while there is something to say.
pub(super) fn page(
    main: &MainView,
    this: &WeakEntity<MainView>,
    shape: EntryShape,
    scroll: &ScrollHandle,
) -> Option<AnyElement> {
    let page = main.vm.all_decided()?;
    let head =
        PageHead::new("differences-title", shape, page.title.clone()).text(page.says.clone());
    let goes_on = MainAction::new("differences-go-on", shape, page.goes_on.clone())
        .last()
        .on_click(on(this, |main, click: &ClickEvent, window, cx| {
            main.press_in_question(Press::GoOn, click, window, cx);
        }));
    let look_up = page.look_up.clone().map(|says| {
        let label = tr!("differences.decided.look_up");
        SideNote::new("differences-look-up", shape, label, says)
    });
    // Nobody pressed anything the moment it came up.
    let said: SharedString = format!("{}. {}", page.title, page.says).into();
    let column = EntryColumn::new("main-differences", tr!("differences.name"), shape)
        .scroll(scroll)
        .child(head)
        .child(div().pb(u(dimension::SPACE_32)).child(goes_on))
        .when_some(look_up, |column, note| column.child(note))
        .child(Announcement::new("differences-said", said));
    Some(column.into_any_element())
}

impl MainView {
    /// What was decided has got into the file. The app says so once, and by the
    /// next refresh there is no question any more: the model has to know first.
    pub(super) fn hear_what_is_settled(&mut self, cx: &mut Context<Self>) {
        let shown = self.state.read(cx).open_vault().map(|vault| vault.id());
        let Some(vault) = shown.and_then(|shown| OpenVaultId::of(shown.session())) else {
            return;
        };
        // Whoever searches meanwhile, or reads what is new, is somewhere else, and
        // a form would take what they type.
        let at_the_page = self.vm.apart() == Some(Apart::Differences(vault));
        let is_here = at_the_page && self.page_is_on_screen();
        let covered = self.is_covered(cx);
        let (things, ready) = self.state.update(cx, |state, _| {
            // It waits until nothing lies over the window.
            let ready = (!covered).then(|| state.take_ready(vault)).flatten();
            (state.take_settled(vault), ready)
        });
        if !things.is_empty() {
            self.vm.settled(vault, &things);
        }
        if let Some((Thing::Entry(id), then)) = ready.filter(|_| is_here) {
            self.wish = Some((EntryKey::new(vault.session(), &id.to_string()), then));
        }
    }

    /// Whoever wants to edit an entry in question is led to the question, and
    /// that is what somebody can do about it. Moving it goes on: the folder is
    /// nothing the question is about. Returns whether there is one.
    pub(super) fn decides_first(
        &mut self,
        key: &EntryKey,
        begin: &Begin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let then = match begin {
            Begin::Places => return false,
            Begin::In(EntryField::Password) => Then::ChangePassword,
            Begin::Name | Begin::In(_) => Then::Edit,
        };
        let Some(entry) = key.in_vault() else {
            return false;
        };
        let state = &self.state;
        if !state.update(cx, |state, cx| state.decide_first(&entry, then, cx)) {
            return false;
        }
        let all = self.state.read(cx).differences(entry.vault);
        let thing = all.and_then(|all| Some(all.then()?.0.clone()));
        self.open_differences(thing.as_ref(), window, cx);
        true
    }

    /// The question is decided and the answer is in the file: what somebody
    /// wanted to do with the entry opens by itself, as the page has said. Not
    /// if the answer took the entry away, or if somebody writes something else.
    pub(super) fn go_on_with_the_wish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, then)) = self.wish.take() else {
            return;
        };
        // A form would take what somebody types into the name of a folder or is
        // about to search for, and none opens under a dialog. "All decided"
        // leads to the entry as well.
        let writes = self.naming.is_some() || self.search_has_focus(window, cx);
        if writes || self.is_covered(cx) || self.is_editing() || !self.vm.is_live(&key) {
            return;
        }
        self.back_to_the_entry(&key, window, cx);
        let begin = match then {
            Then::Edit => Begin::Name,
            Then::ChangePassword => Begin::In(EntryField::Password),
        };
        self.edit_entry(key, begin, window, cx);
    }

    /// To the entry it was about, or to all of them. The keyboard is in the
    /// list.
    pub(super) fn go_on_from_all_decided(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.vm.decided_entry().cloned() {
            Some(entry) => self.back_to_the_entry(&entry, window, cx),
            None => self.go_to(Place::AllItems, window, cx),
        }
        self.focus_list(window, cx);
    }

    /// Whoever came from that entry is back in the list it was in. The answer
    /// may have given it another folder or name, so that the list does not have
    /// it any more: then it is shown among all of them.
    fn back_to_the_entry(&mut self, entry: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.vm.decides_on().is_some() && self.vm.comes_from(entry) {
            self.go_back(window, cx);
        }
        if self.shown() != Some(entry) {
            self.show_entry(entry, window, cx);
        }
    }
}
