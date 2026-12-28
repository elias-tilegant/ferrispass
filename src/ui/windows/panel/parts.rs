//! What the panel draws, apart from the window that holds it: the search
//! over the results, a row, the preview, the bar, and the page that stands in
//! the place of the list or of the whole locked panel.
//!
//! Each function takes what it shows as a model and gives back elements, so
//! the tests read the same ones the window draws. The handlers come from
//! `view.rs`, which decides what a click does.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Text, WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::input::InputState;

use super::view::PanelView;
use crate::app::kinds::EntryKind;
use crate::app::registry::{self, CommandId, SelectedKind, UrlKind};
use crate::app::services::one_time_code;
use crate::keepass::OtpDisplay;
use crate::ui::ds::components::{
    AccessibilityId, ActionBar, Button, CopyState, CopyThread, FieldCard, PageRow, PageRows,
    ResultList, Row, RowDensity, SearchGroup, SearchLine, Shortcut, Tile,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::panel::{BarModel, Hit, PanelVm, PreviewModel, Value};
use crate::{tp, tr};

/// The widest the title of a page gets, in points.
const PAGE_TITLE_WIDTH: f32 = 400.0;

/// The widest the sentence of a page gets, in points: the longest notice of
/// the locked panel stays on one line.
const PAGE_TEXT_WIDTH: f32 = 560.0;

/// How much of the preview's first line the vault's name may take, in points.
const VAULT_WIDTH: f32 = 120.0;

/// The glyph of an entry that shows neither a system id nor an icon of its
/// own: the one of its kind, the globe for a login to a website, and a key
/// for what is no website and no note.
pub(super) fn glyph(hit: &Hit) -> FpIcon {
    match &hit.kind {
        EntryKind::Sap(_) => FpIcon::TypeSap,
        EntryKind::Remote(_) => FpIcon::TypeRemote,
        EntryKind::Server(_) => FpIcon::TypeServer,
        EntryKind::Wifi(_) => FpIcon::TypeWifi,
        EntryKind::Card(_) => FpIcon::TypeCard,
        EntryKind::Web(_) if hit.note => FpIcon::TypeNote,
        EntryKind::Web(_) if hit.url == UrlKind::Web => FpIcon::TypeWeb,
        EntryKind::Web(_) => FpIcon::Key,
    }
}

/// The tile of a row: the id of an SAP system, the icon the entry has in the
/// vault, or its glyph.
fn tile(hit: &Hit) -> Tile {
    let sid = match &hit.kind {
        EntryKind::Sap(sap) => sap.sid.as_ref(),
        _ => None,
    };
    let tile = match (sid, &hit.icon) {
        (Some(sid), _) => Tile::monogram(sid),
        (None, Some(icon)) => Tile::website(Some(icon.clone())),
        (None, None) => Tile::new(glyph(hit)),
    };
    tile.production(hit.production)
}

/// The bar for `model`, without what its buttons do.
pub(super) fn action_bar(model: &BarModel) -> ActionBar {
    let mut bar = ActionBar::new("panel-bar")
        .open(model.actions == Some(true))
        .news(model.news)
        .said(model.said);
    if let Some((keys, words)) = &model.action {
        let action = Shortcut::from_keystroke(keys, words.clone());
        bar = bar.primary(action.gives_way(model.gives.clone()));
    }
    if let Some(notice) = &model.notice {
        bar = bar.notice(notice.clone());
    }
    if let Some(status) = &model.status {
        bar = bar.status(status.clone());
    }
    bar
}

/// The row for `hit` at `index` of `count`. The selected row carries the
/// bar's sentence as its description. Its id is `fp.panel.row.<index>`.
pub(super) fn row(
    hit: &Hit,
    index: usize,
    count: usize,
    selected: bool,
    description: &SharedString,
) -> Row {
    let mut row = Row::new(
        ("panel-row", index),
        index,
        count,
        hit.parts.clone(),
        tile(hit),
        // Vaults carry no kind yet: the same mark on every row says nothing.
        None,
    )
    .density(RowDensity::Panel48)
    .selected(selected)
    .accessibility_id(AccessibilityId::new("panel", "row", index));
    if let Some(role) = &hit.role {
        row = row.role_mark(role.clone(), hit.production);
    }
    if let Ok(number) = u8::try_from(index + 1)
        && number <= 9
    {
        row = row.shortcut_index(number);
    }
    if selected && !description.is_empty() {
        row = row.description(description.clone());
    }
    row
}

/// What VoiceOver reads with the element that has the focus: what the bar
/// says, and nothing while the action list is open, whose own row has the
/// focus then and says it itself.
fn description(vm: &PanelVm, bar: &BarModel) -> SharedString {
    if vm.actions().is_some() {
        return SharedString::default();
    }
    action_bar(bar).description_text()
}

/// The search line over the results, under one node. A click on a row picks
/// it, also while the action list is open, which it closes. The results do not
/// have the keys then, so none of their rows says it is the one with the
/// focus. They fade into `surface`, which they lie on.
pub(super) fn search_group(
    vm: &PanelVm,
    search: &Entity<InputState>,
    missing: Option<&Missing>,
    bar: &BarModel,
    thread: CopyThread,
    view: &WeakEntity<PanelView>,
    surface: Hsla,
) -> SearchGroup {
    let description = description(vm, bar);
    let hits: Vec<Hit> = vm.results().to_vec();
    let count = hits.len();
    let selected = vm.selection().index();
    let flashing = vm.flashing_row();
    let picked = view.clone();
    let row_description = description.clone();
    let list = ResultList::new(
        "panel-results",
        tr!("a11y.results"),
        count,
        move |index, _, _| {
            row(
                &hits[index],
                index,
                count,
                selected == Some(index),
                &row_description,
            )
            .copied(flashing == Some(index))
        },
    )
    .selected(selected)
    .focused(vm.actions().is_none())
    .inset(dimension::SPACE_8)
    .fades_into(surface)
    .on_pick(move |index, _, cx| {
        let _ = picked.update(cx, |view, cx| view.pick(index, cx));
    })
    .report_drawn(vm.drawn())
    .report_in_view(vm.in_view());
    let vault = vm.vault_name().cloned().unwrap_or_default();
    let line = SearchLine::new(
        "panel-search",
        search,
        tr!("quick.header.searching_vault", vault = vault),
    )
    .thread(thread)
    .accessibility_id(AccessibilityId::new("panel", "search", 0));
    let group = SearchGroup::new("panel-search-group", tr!("a11y.search"), line, list);
    // No row can carry a description while there is none: the search says what
    // the page says, and what the bar does. With a row for each other vault
    // the selected one says it (`vault_rows`), and saying it here as well would
    // have it read out twice.
    match missing {
        Some(missing) if vm.actions().is_none() => {
            if missing.goes_on {
                group
            } else {
                group.description(missing.description(&description))
            }
        }
        None if count == 0 && !description.is_empty() => group.description(description),
        _ => group,
    }
}

/// What a click on a card does: copies the value it is for.
pub(super) type CopyHandler = Rc<dyn Fn(Value, &ClickEvent, &mut Window, &mut App)>;

/// The time of the selected entry's one-time code, without the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CodeTime {
    remaining: Duration,
    period: Duration,
    about_to_end: bool,
}

impl CodeTime {
    pub(super) fn of(otp: &OtpDisplay) -> Self {
        Self {
            remaining: otp.remaining,
            period: otp.period,
            about_to_end: one_time_code::about_to_end(otp),
        }
    }
}

/// What the preview shows, before it is put in place: the entry's title, what
/// it is and its vault, and a card for each value it has.
pub(super) struct PreviewParts {
    pub(super) title: SharedString,
    pub(super) about: SharedString,
    pub(super) vault: SharedString,
    pub(super) cards: Vec<(Value, FieldCard)>,
    /// What stands in the place of the cards when there is none: a text of
    /// its own, or VoiceOver finds no cards and no word on why.
    pub(super) nothing: Text,
}

/// Builds the preview of `model`, with `code` as the time of its one-time
/// code. A card stands for the user name, the password, the one-time code
/// and the address, in this order, and only for what the entry has. Each
/// names the keys the command table has for it. What else a card or a network
/// has to copy is in the action list. `copied` says what a card
/// shows of a copy, `on_copy` copies.
///
/// No secret comes in here: the cards draw dots for the password and the
/// code.
pub(super) fn preview(
    model: &PreviewModel,
    code: Option<CodeTime>,
    copied: impl Fn(Value) -> CopyState,
    on_copy: &CopyHandler,
) -> PreviewParts {
    let card = |what: Value, card: FieldCard| {
        let on_copy = on_copy.clone();
        let keys = registry::command(what.command())
            .and_then(|spec| registry::keys_on(spec, Some(model.kind)).first().copied())
            .unwrap_or_default();
        let card = card
            .shortcut(keys)
            .copied(copied(what))
            .on_copy(move |event, window, cx| on_copy(what, event, window, cx));
        (what, card)
    };
    let user = model
        .user
        .clone()
        .map(|user| card(Value::User, FieldCard::user("panel-card-user", user)));
    let password = model
        .has_password
        .then(|| card(Value::Password, FieldCard::password("panel-card-password")));
    let code = code.filter(|_| model.has_code).map(|code| {
        let shown = if model.waits_for_code && code.about_to_end {
            let seconds = one_time_code::countdown_seconds(code.remaining);
            FieldCard::next_code("panel-card-code", seconds)
        } else {
            FieldCard::code("panel-card-code", code.remaining, code.period)
        };
        card(Value::Code, shown)
    });
    let address = model.address.as_ref().map(|address| {
        card(
            Value::Address,
            FieldCard::address("panel-card-address", address),
        )
    });
    PreviewParts {
        title: model.title.clone(),
        about: model.about.clone(),
        vault: model.vault.clone(),
        cards: [user, password, code, address]
            .into_iter()
            .flatten()
            .collect(),
        nothing: Text::new(
            ElementId::Name("panel-preview-nothing".into()),
            match model.kind {
                _ if model.note => tr!("quick.preview.note"),
                SelectedKind::Card { .. } | SelectedKind::Wifi => tr!("quick.preview.by_actions"),
                _ => tr!("quick.preview.nothing"),
            },
        ),
    }
}

/// How far under its top a line of `style` has the foot of its letters, in
/// points: the letters stand in the middle of the line, and in San Francisco
/// their foot is 0.36 of their size under that.
const fn baseline(style: TextStyle) -> f32 {
    style.line_height() / 2. + 0.36 * style.size()
}

/// Puts the preview's parts in place: the title on up to two lines with the
/// vault at the end of the first, what the entry is, then the cards. All four
/// fit under a title of two lines. A display so low that they do not lets
/// the cards scroll.
///
/// The open action list, `actions`, stands in the place of the cards. Cards
/// under it would be cut off at its edge, and a press that closes it would
/// copy what is on the one beneath. The title stays, since the list is about
/// that entry, and a list with more rows than there is room under it scrolls.
pub(super) fn assemble_preview(
    parts: PreviewParts,
    actions: Option<AnyElement>,
    colors: &ColorSet,
) -> Div {
    let PreviewParts {
        title,
        about,
        vault,
        cards,
        nothing,
    } = parts;
    let head = div()
        .flex()
        .flex_col()
        .flex_none()
        .child(
            div()
                .flex()
                .items_start()
                .gap(u(dimension::SPACE_12))
                .child(
                    div()
                        .debug_selector(|| "fp-preview-title".into())
                        .flex_1()
                        .min_w(px(0.))
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_style(TextStyle::Title3)
                        .text_color(colors.text_primary.hsla)
                        .child(title),
                )
                .child(
                    div()
                        .debug_selector(|| "fp-preview-vault".into())
                        .flex_none()
                        .pt(u(baseline(TextStyle::Title3) - baseline(TextStyle::Callout)))
                        .max_w(u(VAULT_WIDTH))
                        .truncate()
                        .text_style(TextStyle::Callout)
                        .text_color(colors.text_secondary.hsla)
                        .ends_at_edge()
                        .child(vault),
                ),
        )
        .child(
            div()
                .debug_selector(|| "fp-preview-about".into())
                // As high without a word in it, so that the cards of every
                // entry begin at the same height.
                .h(u(TextStyle::Callout.line_height()))
                .truncate()
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(about),
        );
    let cards = match actions {
        Some(_) => None,
        None => Some(cards),
    };
    let actions = actions.map(|list| {
        div()
            .debug_selector(|| "fp-preview-actions".into())
            .flex()
            .flex_col()
            .justify_end()
            .flex_1()
            .min_h(px(0.))
            // 8 points above and under it, where the head and the cards keep
            // 12 and 16.
            .mt(-u(dimension::SPACE_4))
            .mb(-u(dimension::SPACE_8))
            .child(list)
    });
    div()
        .debug_selector(|| "fp-preview".into())
        .size_full()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_12))
        .p(u(dimension::SPACE_16))
        .child(head)
        .children(actions)
        .children(cards.map(|cards| {
            let empty = cards.is_empty();
            div()
                .id("panel-cards")
                .debug_selector(|| "fp-preview-cards".into())
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .gap(u(dimension::SPACE_8))
                // Room for the focus ring, which goes around a card and
                // would be cut off at the edge of what scrolls.
                .m(-u(dimension::SPACE_4))
                .p(u(dimension::SPACE_4))
                .overflow_y_scroll()
                .children(cards.into_iter().map(|(value, card)| {
                    div()
                        .debug_selector(move || card_selector(value).into())
                        .flex_none()
                        .child(card)
                }))
                .when(empty, |this| {
                    this.child(
                        div()
                            .debug_selector(|| "fp-preview-nothing".into())
                            .text_style(TextStyle::Body)
                            .text_color(colors.text_secondary.hsla)
                            .child(nothing),
                    )
                })
        }))
}

/// How the tests find the card of `value`.
fn card_selector(value: Value) -> &'static str {
    match value {
        Value::User => "fp-preview-user",
        Value::Password => "fp-preview-password",
        Value::Code => "fp-preview-code",
        Value::Address => "fp-preview-address",
        Value::Network => "fp-preview-network",
        Value::CardNumber => "fp-preview-card-number",
        Value::Pin => "fp-preview-pin",
        Value::SecurityCode => "fp-preview-security-code",
    }
}

/// What stands in the place of an empty list: what is the matter, what helps,
/// and the buttons for it. While other vaults are unlocked, a search without a
/// match has a row for each of them, or says what has to be done first.
pub(super) struct Missing {
    pub(super) title: SharedString,
    pub(super) text: SharedString,
    /// The rows for the other vaults are there.
    pub(super) goes_on: bool,
    pub(super) open_app: Option<Button>,
    pub(super) new_entry: Option<Button>,
}

impl Missing {
    /// What VoiceOver reads of the page, and then what the `bar` says.
    fn description(&self, bar: &str) -> SharedString {
        let page = format!("{}. {}", self.title, self.text);
        if bar.is_empty() {
            page.into()
        } else {
            format!("{page} {bar}").into()
        }
    }
}

/// For a search without a match, or a vault without an entry. `None` while
/// there are rows to show. `entry_waits`: the main window has an entry that is
/// not saved yet, and it would be lost if another vault was shown there.
pub(super) fn missing(vm: &PanelVm, vault: &SharedString, entry_waits: bool) -> Option<Missing> {
    let others = vm.other_vaults();
    let new_entry = registry::command(CommandId::APP_NEW_ENTRY).map(|spec| {
        let button = Button::secondary("panel-new-entry", (spec.label)()).edged();
        spec.keys
            .iter()
            .take(1)
            .fold(button, |button, keys| button.shortcut(keys))
    });
    if vm.no_match() {
        let entry_waits = entry_waits && !others.rows().is_empty();
        Some(Missing {
            title: tr!("quick.no_match.text", vault = vault),
            text: match others.more() {
                _ if entry_waits => tr!("quick.no_match.entry_waits"),
                0 => tr!("quick.no_match.hint"),
                more => tp!("quick.no_match.more_vaults", more),
            },
            goes_on: !entry_waits && !others.rows().is_empty(),
            open_app: entry_waits.then(|| {
                Button::secondary("panel-no-match-open", tr!("quick.locked.open_app")).edged()
            }),
            new_entry,
        })
    } else if vm.nothing_saved() {
        Some(Missing {
            title: tr!("quick.empty.text", vault = vault),
            text: tr!("quick.empty.hint"),
            goes_on: false,
            open_app: None,
            new_entry,
        })
    } else {
        None
    }
}

/// The rows for the other vaults, without what a press on one does. The one
/// Return takes has the page and the bar in its description, as a selected
/// result has the bar: that row is what VoiceOver reads. Its name is what the
/// bar says Return does, so of the bar only the rest is in there.
pub(super) fn vault_rows(
    vm: &PanelVm,
    missing: &Missing,
    bar: &BarModel,
    on_press: impl Fn(&Path, &ClickEvent, &mut Window, &mut App) + 'static,
) -> PageRows {
    let besides = BarModel {
        action: None,
        ..bar.clone()
    };
    let about = missing.description(&description(vm, &besides));
    let others = vm.other_vaults().rows();
    let rows = others.iter().map(|vault| {
        let (label, gives) = vault.label();
        PageRow {
            id: Arc::<Path>::from(vault.path.as_path()).into(),
            icon: FpIcon::Search,
            label,
            gives,
        }
    });
    let rows = rows.collect();
    // What was drawn is what the press means, whatever is there by then.
    let paths: Vec<PathBuf> = others.iter().map(|vault| vault.path.clone()).collect();
    PageRows::new(
        "panel-other-vaults",
        tr!("quick.no_match.other_vaults"),
        rows,
        move |at, click, window, cx| on_press(&paths[at], click, window, cx),
    )
    .selected(vm.other_vaults().selected(), about)
    .covered(vm.actions().is_some())
    .report_drawn(vm.drawn())
}

/// A page in the middle of the panel: a picture, a title, a sentence and
/// what to press, one under the other. The sentence keeps the room of two
/// lines and the buttons keep theirs, so that nothing moves when the sentence
/// changes or a button goes, while a vault opens or the action list is open.
/// Where it is higher than its room, with large text on a small display, it
/// starts at the top and scrolls, so that its buttons stay in reach.
pub(super) fn page(
    picture: Option<AnyElement>,
    title: impl IntoElement,
    sentence: impl IntoElement,
    buttons: Vec<Button>,
    colors: &ColorSet,
) -> Stateful<Div> {
    page_with_rows(picture, title, sentence, None, buttons, colors)
}

/// The same with `rows` between the sentence and the buttons.
pub(super) fn page_with_rows(
    picture: Option<AnyElement>,
    title: impl IntoElement,
    sentence: impl IntoElement,
    rows: Option<PageRows>,
    buttons: Vec<Button>,
    colors: &ColorSet,
) -> Stateful<Div> {
    let pictured = picture.is_some();
    // Half of the room that is left, above and under it. A centered column
    // would lose its top where there is none.
    let rest = || div().flex_1().min_h(px(0.));
    div()
        .id("panel-page")
        .debug_selector(|| "fp-panel-page".into())
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .overflow_y_scroll()
        .px(u(dimension::SPACE_24))
        .child(rest())
        .children(
            picture.map(|picture| div().flex_none().pb(u(dimension::SPACE_16)).child(picture)),
        )
        .child(
            div()
                .debug_selector(|| "fp-panel-page-title".into())
                .flex_none()
                .max_w(u(PAGE_TITLE_WIDTH))
                .text_center()
                .text_style(TextStyle::Title2)
                .text_color(colors.text_primary.hsla)
                .child(title),
        )
        .child(
            div()
                .debug_selector(|| "fp-panel-page-text".into())
                .flex_none()
                .pt(u(dimension::SPACE_6))
                .max_w(u(PAGE_TEXT_WIDTH))
                .min_h(u(dimension::SPACE_6 + 2. * TextStyle::Body.line_height()))
                .text_center()
                .text_style(TextStyle::Body)
                .text_color(colors.text_secondary.hsla)
                .child(sentence),
        )
        .children(rows)
        .child(
            div()
                .debug_selector(|| "fp-panel-page-buttons".into())
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(u(dimension::SPACE_8))
                .pt(u(dimension::SPACE_16))
                .min_h(u(dimension::SPACE_16
                    + if pictured {
                        dimension::HEIGHT_CAPSULE
                    } else {
                        dimension::HEIGHT_CONTROL
                    }))
                .children(buttons),
        )
        .child(rest())
}

/// The row of each result, as the list draws it, for the tests.
#[cfg(test)]
pub(super) fn rows_of(vm: &PanelVm) -> Vec<Row> {
    let description = description(vm, &vm.bar(Default::default()));
    let count = vm.results().len();
    vm.results()
        .iter()
        .enumerate()
        .map(|(index, hit)| {
            row(
                hit,
                index,
                count,
                vm.selection().index() == Some(index),
                &description,
            )
        })
        .collect()
}
