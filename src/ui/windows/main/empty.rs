//! What stands on the right while no entry is shown.
//!
//! Each of these pages says where to go from here, and names only what is
//! there: a new vault offers its first entry and nothing about imports. The
//! figure on a page is Ferris, one at a time, and he is not there while a
//! vault that could hold what was searched for is locked.

use gpui::{
    AnyElement, App, ClickEvent, ElementId, Entity, IntoElement as _, ParentElement as _,
    ScrollHandle, SharedString, Styled as _, WeakEntity, Window, div, prelude::FluentBuilder as _,
    px,
};

use super::list::{row_id, row_part};
use super::{MainView, on};
use crate::app::actions::NewEntry;
use crate::tr;
use crate::ui::ds::components::main_window::{
    AxisLine, BlankTitle, ENTRY_ROW_GAP, EntryColumn, EntryShape, MainAction, QuietVerb, Shelf,
    Welcome,
};
use crate::ui::ds::components::{FerrisMoment, Holds};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::{ListKind, NamedVault, NoMatch, NothingSelected, Page, Place};

/// The page the model asks for, or nothing for the page of an entry.
pub(super) fn page(
    view: &Entity<MainView>,
    scroll: &ScrollHandle,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let this = &view.downgrade();
    let main = view.read(cx);
    let shape = main.shape(window, cx);
    // He keeps still while something lies over the page.
    let covered = main.covered || main.menu.is_some();
    let children = match main.vm.page()? {
        Page::Entry(_) => return None,
        Page::NewVault => return Some(new_vault(main, shape, covered)),
        Page::NoFavorites => return Some(no_favorites(this, covered)),
        Page::NothingSelected(page) => nothing_selected(main, this, page, shape, covered),
        Page::EmptyPlace(words) => vec![
            AxisLine::bare(shape)
                .child(BlankTitle::new("main-blank", words.clone()))
                .into_any_element(),
        ],
        Page::NoMatch(page) => no_match(main, this, page, shape, covered),
    };
    let mut column = EntryColumn::new("main-page", tr!("main.region.entry"), shape).scroll(scroll);
    for child in children {
        column = column.child(child);
    }
    Some(column.into_any_element())
}

fn new_vault(main: &MainView, shape: EntryShape, covered: bool) -> AnyElement {
    // He waves once for each vault, so the picture belongs to this one.
    let id = ElementId::from((ElementId::from("main-made-room"), main.vault_name()));
    Welcome::new(
        FerrisMoment::made_room(id).covered(covered),
        BlankTitle::new("main-blank", tr!("main.start.title")).text(tr!("main.start.playful.text")),
    )
    .action(
        MainAction::new("main-start", shape, tr!("main.start.create"))
            .keys("cmd-n")
            .focus_handle(main.start_focus.clone())
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewEntry), cx)),
    )
    .into_any_element()
}

fn no_favorites(this: &WeakEntity<MainView>, covered: bool) -> AnyElement {
    let all = QuietVerb::new("main-show-all", tr!("main.favorites.show_all")).on_click(on(
        this,
        |main, _: &ClickEvent, window, cx| {
            main.go_to(Place::AllItems, window, cx);
            main.focus_list(window, cx);
        },
    ));
    Welcome::new(
        FerrisMoment::star_is_taken("main-star-taken").covered(covered),
        BlankTitle::new("main-blank", tr!("main.favorites.title"))
            .text(tr!("main.favorites.playful.text")),
    )
    .other(all)
    .into_any_element()
}

/// The entries used last, by day, to go on with one of them.
fn nothing_selected(
    main: &MainView,
    this: &WeakEntity<MainView>,
    page: &NothingSelected,
    shape: EntryShape,
    covered: bool,
) -> Vec<AnyElement> {
    let ferris = if page.asleep {
        FerrisMoment::turned_in("main-ferris-late")
    } else {
        let holds = match page.holds {
            Some(ListKind::Remote) => Holds::Plug,
            Some(ListKind::Web) => Holds::Globe,
            _ => Holds::Key,
        };
        FerrisMoment::back_to_where_you_were("main-ferris", holds)
    };
    let title = if page.days.is_empty() {
        tr!("main.recent.fresh")
    } else {
        tr!("main.recent.title")
    };
    let mut children = vec![
        Shelf::new(
            shape,
            ferris.width(Shelf::figure_width(shape)).covered(covered),
            BlankTitle::new("main-blank", title).text(page.hint.clone()),
        )
        .into_any_element(),
    ];
    let vault = main.vault_name();
    for (at, day) in page.days.iter().enumerate() {
        let mut line = AxisLine::rows(shape, day.word.clone());
        if at == 0 {
            line = line.under_a_shelf();
        }
        for row in &day.rows {
            let key = row.key.clone();
            let drawn = row_part(row_id("main-recent", row), row, vault.clone())
                .opens(tr!("main.tools.open"))
                .on_click(on(this, move |main, _: &ClickEvent, window, cx| {
                    main.show_entry(&key, window, cx);
                }));
            // The tile stands on the axis and the role ends with the line. The
            // surface under the pointer reaches past both.
            let row = div().mx(px(-dimension::SPACE_8)).pb(u(ENTRY_ROW_GAP));
            line = line.child(row.child(drawn));
        }
        children.push(line.into_any_element());
    }
    children
}

fn no_match(
    main: &MainView,
    this: &WeakEntity<MainView>,
    page: &NoMatch,
    shape: EntryShape,
    covered: bool,
) -> Vec<AnyElement> {
    let title = BlankTitle::new("main-blank", tr!("main.no_match.title", query = page.query))
        .text(page.sentence.clone());
    let mut children = vec![if page.ferris {
        // He comes once the typing rests, and has his room before that.
        // Nobody sees him then, so he keeps still.
        let ferris = FerrisMoment::upside_down("main-upside-down")
            .width(Shelf::figure_width(shape))
            .covered(covered || !main.rested);
        let figure = div()
            .when(!main.rested, |this| this.invisible())
            .child(ferris);
        Shelf::new(shape, figure, title).into_any_element()
    } else {
        AxisLine::bare(shape).child(title).into_any_element()
    }];
    let mut lines = Vec::new();
    let vaults = |label: SharedString, vaults: &[NamedVault], verb: Option<SharedString>| {
        let line =
            vaults
                .iter()
                .enumerate()
                .fold(AxisLine::new(shape, label), |line, (at, vault)| {
                    let verb = verb.clone().map(|word| {
                        let path = vault.path.clone();
                        let id =
                            ElementId::from((ElementId::from("main-open-vault"), word.clone()));
                        QuietVerb::new((id, SharedString::from(at.to_string())), word)
                            .description(vault.name.clone())
                            .on_click(on(this, move |main, _: &ClickEvent, window, cx| {
                                let (open, path) = (main.host.open_vault.clone(), path.clone());
                                window.defer(cx, move |window, cx| open(path, window, cx));
                            }))
                    });
                    line.text(vault.name.clone(), verb)
                });
        (!vaults.is_empty()).then_some(line)
    };
    lines.extend(vaults(tr!("main.no_match.in"), &page.searched, None));
    lines.extend(vaults(
        tr!("main.no_match.not_in"),
        &page.not_searched,
        Some(tr!("main.no_match.switch")),
    ));
    lines.extend(vaults(
        tr!("main.no_match.locked"),
        &page.locked,
        Some(tr!("main.no_match.unlock")),
    ));
    let create = QuietVerb::new("main-create", tr!("main.no_match.create"))
        .keys("cmd-n")
        .on_click(|_, window, cx| window.dispatch_action(Box::new(NewEntry), cx));
    lines.push(AxisLine::new(shape, tr!("main.no_match.instead")).text(
        tr!("main.no_match.new_entry", query = page.query),
        Some(create),
    ));
    let first = lines.remove(0);
    children.push(if page.ferris {
        first.under_a_shelf().into_any_element()
    } else {
        first.into_any_element()
    });
    children.extend(lines.into_iter().map(|line| line.into_any_element()));
    children
}
