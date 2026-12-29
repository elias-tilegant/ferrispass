//! The page "Differences" begins with once a hundred entries and more are
//! open: how many there are, the few somebody has to look at, and the verb that
//! leads there.
//!
//! What it says is worked out in `ui::vm::main::differences`. It answers
//! nothing, and the list beside it marks no row.

use gpui::{
    AnyElement, ClickEvent, IntoElement as _, ScrollHandle, WeakEntity, prelude::FluentBuilder as _,
};

use super::at_once::tallies;
use super::differences::Press;
use super::{MainView, on};
use crate::tr;
use crate::ui::ds::components::main_window::{EntryColumn, EntryShape, MainAction, QuietVerb};
use crate::ui::ds::components::security::{PageHead, SideNote, StartAction};

/// The page, while no question is selected and there are so many of them.
pub(super) fn page(
    main: &MainView,
    this: &WeakEntity<MainView>,
    shape: EntryShape,
    scroll: &ScrollHandle,
) -> Option<AnyElement> {
    let page = main.vm.overview()?;
    let later = QuietVerb::new("differences-later", tr!("save.two_versions.later"))
        .keys("escape")
        .edged()
        .on_click(on(this, |main, click: &ClickEvent, window, cx| {
            main.decide_later(click, window, cx);
        }));
    let verb = MainAction::new("differences-begin", shape, page.verb.clone()).on_click(on(
        this,
        |main, click: &ClickEvent, window, cx| {
            main.press_in_question(Press::GoOn, click, window, cx);
        },
    ));
    let note = |id, label, text| SideNote::new(id, shape, label, text);
    let one_by_one = page.one_by_one.clone().map(|text| {
        let label = tr!("differences.many.one_by_one");
        note("differences-one-by-one", label, text)
    });
    let why = page.why_so_many.clone().map(|text| {
        let label = tr!("differences.many.why_label");
        note("differences-why-so-many", label, text)
    });
    let column = EntryColumn::new("main-differences", tr!("differences.name"), shape)
        .verbs([later.into_any_element()])
        .scroll(scroll)
        .child(
            PageHead::new("differences-title", shape, page.title.clone()).text(page.says.clone()),
        )
        .child(StartAction::new(shape, verb))
        .child(tallies(shape, &page.kinds))
        .when_some(one_by_one, |column, note| column.child(note))
        .when_some(why, |column, note| column.child(note));
    Some(column.into_any_element())
}
