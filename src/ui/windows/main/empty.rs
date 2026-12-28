//! What stands on the right while no entry is shown.
//!
//! Each of these pages says where to go from here, and names only what is
//! there: a new vault offers its first entry and nothing about imports. The
//! figure on a page is Ferris, one at a time. After a search without a match he
//! claims no more than the page does: beside a locked vault he sleeps on a chest
//! that is shut.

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
    VerbTone, Welcome,
};
use crate::ui::ds::components::{FerrisMoment, Holds};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::{ListKind, Looked, NamedVault, NoMatch, NothingSelected, Page, Place};

/// The page the model asks for, that of a folder among them, or nothing for
/// the page of an entry.
pub(super) fn page(
    view: &Entity<MainView>,
    scroll: &ScrollHandle,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let this = &view.downgrade();
    let main = view.read(cx);
    let shape = main.shape(window, cx);
    // He keeps still while something lies over the page, and does not come at
    // all beside a save that failed or an entry that is lost.
    let covered = main.covered || main.menu.is_some();
    let quiet = main.vm.unsaved().is_some() || main.state.read(cx).speaks_of_a_lost_draft();
    let children = match main.vm.page()? {
        Page::Entry(_) | Page::Versions(_) => return None,
        Page::Folder(page) => return Some(super::folders::page(main, this, page, shape, scroll)),
        Page::Apart => return super::security::page(main, this, shape, scroll),
        Page::NewVault => return Some(new_vault(main, shape, covered, quiet)),
        Page::NoFavorites => return Some(no_favorites(this, shape, covered, quiet)),
        Page::NothingSelected(page) => nothing_selected(main, this, page, shape, covered, quiet),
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

fn new_vault(main: &MainView, shape: EntryShape, covered: bool, quiet: bool) -> AnyElement {
    let title = BlankTitle::new("main-blank", tr!("main.start.title"));
    let welcome = if quiet {
        Welcome::plain(title.text(tr!("main.start.text")))
    } else {
        // He waves once for each vault, so the picture belongs to this one.
        let id = ElementId::from((ElementId::from("main-made-room"), main.vault_name()));
        Welcome::new(
            FerrisMoment::made_room(id).covered(covered),
            title.text(tr!("main.start.playful.text")),
        )
    };
    let welcome = welcome.action(
        MainAction::new("main-start", shape, tr!("main.start.create"))
            .keys("cmd-n")
            .focus_handle(main.start_focus.clone())
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewEntry), cx)),
    );
    welcome.into_any_element()
}

fn no_favorites(
    this: &WeakEntity<MainView>,
    shape: EntryShape,
    covered: bool,
    quiet: bool,
) -> AnyElement {
    let title = BlankTitle::new("main-blank", tr!("main.favorites.title"));
    // On one line where it fits. Where it does not, each sentence has its own,
    // so that the keys do not stand alone on the second.
    let text = tr!("main.favorites.playful.text");
    let text = if shape.narrow() {
        text
    } else {
        text.replace('\n', " ").into()
    };
    let all = QuietVerb::new("main-show-all", tr!("main.favorites.show_all")).on_click(on(
        this,
        |main, _: &ClickEvent, window, cx| {
            main.go_to(Place::AllItems, window, cx);
            main.focus_list(window, cx);
        },
    ));
    let welcome = if quiet {
        Welcome::plain(title.text(tr!("main.favorites.text")))
    } else {
        Welcome::new(
            FerrisMoment::star_is_taken("main-star-taken").covered(covered),
            title.text(text),
        )
    };
    welcome.other(all).into_any_element()
}

/// The entries used last, by day, to go on with one of them, or some of the
/// favorites before anything was used.
fn nothing_selected(
    main: &MainView,
    this: &WeakEntity<MainView>,
    page: &NothingSelected,
    shape: EntryShape,
    covered: bool,
    quiet: bool,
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
    let title = if page.fresh {
        tr!("main.recent.fresh")
    } else {
        tr!("main.recent.title")
    };
    let title = BlankTitle::new("main-blank", title).text(page.hint.clone());
    let mut children = vec![if quiet {
        AxisLine::bare(shape).child(title).into_any_element()
    } else {
        let ferris = ferris.width(Shelf::figure_width(shape)).covered(covered);
        Shelf::new(shape, ferris, title).into_any_element()
    }];
    let vault = main.vault_name();
    for (at, offer) in page.offers.iter().enumerate() {
        let alone = offer
            .rows
            .first()
            .is_some_and(|row| row.second_line.is_none());
        let mut line = AxisLine::rows(shape, offer.word.clone(), alone);
        if at == 0 && !quiet {
            line = line.under_a_shelf();
        }
        for row in &offer.rows {
            let key = row.key.clone();
            let drawn = row_part(row_id("main-recent", &row.key), row, vault.clone())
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
    // With little room the word that was searched for stands in the field
    // alone, or the title takes three lines.
    let title = if shape.narrow() {
        tr!("main.no_match.title_short")
    } else {
        tr!("main.no_match.title", query = page.query)
    };
    let title = BlankTitle::new("main-blank", title).text(page.sentence.clone());
    let mut children = vec![if let Some(looked) = page.ferris {
        // He comes once the typing rests, and has his room before that.
        // Nobody sees him then, so he keeps still.
        let ferris = match looked {
            Looked::Everywhere => FerrisMoment::upside_down("main-upside-down"),
            Looked::NotInTheLocked => FerrisMoment::turned_in("main-ferris-shut-chest"),
        };
        let ferris = ferris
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
                                main.open_vault(path.clone(), window, cx);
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
    let create = |word| {
        QuietVerb::new("main-create", word)
            .keys("cmd-n")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewEntry), cx))
    };
    let instead = AxisLine::new(shape, tr!("main.no_match.instead"));
    lines.push(if shape.narrow() {
        instead.verb(create(tr!("main.tools.new_entry")).tone(VerbTone::Primary))
    } else {
        instead.text(
            tr!("main.no_match.new_entry", query = page.query),
            Some(create(tr!("main.no_match.create"))),
        )
    });
    let first = lines.remove(0);
    children.push(if page.ferris.is_some() {
        first.under_a_shelf().into_any_element()
    } else {
        first.into_any_element()
    });
    children.extend(lines.into_iter().map(|line| line.into_any_element()));
    children
}
