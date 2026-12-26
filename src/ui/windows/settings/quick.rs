//! Quick Access: what opens it, and what FerrisPass types into other windows.

use gpui::{Context, ElementId, ParentElement as _, SharedString, Styled as _, Window, div};
use gpui_component::FocusableExt as _;
use gpui_component::input::Input;

use super::general::switch_row;
use super::steps::Step;
use super::{SettingsView, Stop, sorted, words};
use crate::app::services::hotkeys::Shortcut;
use crate::app::services::settings::SettingsStore;
use crate::app::services::{shortcuts, system_state};
use crate::tr;
use crate::ui::ds::components::main_window::QuietVerb;
use crate::ui::ds::components::settings::{
    AskField, ChoiceRows, KeyCaps, OptionGroup, OptionPage, OptionRow, Recorder, RecorderShows,
    RowText, Unfolds,
};
use crate::ui::ds::components::{InputKeys as _, OneLine};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::settings::quick::{self, Facts, Order, OrderChoice, ShortcutRow, Shows};
use crate::ui::vm::settings::{Group, Page};

fn shortcut_row(which: Shortcut, id: &'static str, row: ShortcutRow) -> OptionRow {
    let (about, notes) = sorted(id, &row.notes);
    let listens = matches!(row.shows, Shows::Listening(_) | Shows::Refused(_));
    let shows = match row.shows {
        Shows::Keys(keys) => RecorderShows::Keys(keys),
        Shows::Refused(keys) => RecorderShows::Refused(keys),
        Shows::Listening(words) => RecorderShows::Listening(words),
        Shows::Nothing(words) => RecorderShows::Nothing(words),
    };
    let mut field = Recorder::new((ElementId::from(id), "keys"), shows, row.label).on_record(
        move |_, window, cx| {
            if listens {
                shortcuts::cancel(cx);
            } else {
                shortcuts::listen(which, window, cx);
            }
        },
    );
    if let Some(name) = row.remove {
        field = field.on_remove(name, |_, _, cx| shortcuts::remove_quick_access(cx));
    }
    let row = OptionRow::new(id, row.name).about(about).control(field);
    notes.into_iter().fold(row, OptionRow::under)
}

impl SettingsView {
    pub(super) fn quick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> OptionPage {
        let page = Facts::read(cx).page();
        let open = OptionGroup::new("open-group", Group::Open.head())
            .row(shortcut_row(Shortcut::QuickAccess, "open", page.open))
            .row(switch_row(
                "menu-bar-item",
                &page.menu_bar_item,
                quick::switch_menu_bar_item,
            ));
        let mut typing = OptionGroup::new("typing-group", Group::Typing.head()).row(switch_row(
            "typing",
            &page.typing,
            quick::switch_typing,
        ));
        if let Some(row) = page.type_in {
            typing = typing.row(shortcut_row(Shortcut::AutoType, "type-in", row));
        }
        if let Some(permission) = page.permission {
            let button = QuietVerb::new("permission-ask", permission.button)
                .leads_out()
                .on_click(|_, _, cx| system_state::ask_for_typing(cx));
            typing = typing.row(
                OptionRow::new("permission", permission.name)
                    .about(permission.about)
                    .verb(button),
            );
        }
        if let Some(order) = page.order {
            typing = typing.row(self.order_row(order, window, cx));
        }
        self.page(Page::Quick.title()).group(open).group(typing)
    }

    fn order_row(
        &mut self,
        order: Order,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OptionRow {
        let focus = self.stop(Stop::Order, cx);
        let unfolded = match self.step {
            Some(Step::Order { own }) => Some(own),
            _ => None,
        };
        let verb = |label: SharedString| QuietVerb::new("order-change", label).focus_handle(focus);
        let mut row = OptionRow::new("order", order.name.clone());
        row = if unfolded.is_some() {
            let done = verb(tr!("common.done")).keys("escape");
            row.verb(done.on_click(cx.listener(|view, _, window, cx| {
                view.write_order(cx);
                if view.wrong.is_none() {
                    view.back(window, cx);
                }
            })))
        } else {
            row.verb(
                verb(order.change.clone())
                    .on_click(cx.listener(|view, _, window, cx| view.unfold_order(window, cx))),
            )
        };
        if !order.parts.is_empty() {
            let parts = KeyCaps::new(order.parts.clone()).small();
            let parts = parts.as_one_text("order-parts");
            row = row.under(div().pt(u(dimension::SPACE_8)).child(parts));
        }
        let (_, broken) = sorted("order-broken", order.broken.as_slice());
        row = broken.into_iter().fold(row, OptionRow::under);
        let Some(own) = unfolded else {
            return row;
        };
        let (labels, mut chosen) = words(&order.choices);
        let values: Vec<OrderChoice> = order.choices.iter().map(|choice| choice.value).collect();
        if own {
            chosen = values
                .iter()
                .position(|choice| *choice == OrderChoice::Own)
                .unwrap_or(chosen);
        }
        let own_name = labels[chosen].clone();
        let this = cx.weak_entity();
        let rows = ChoiceRows::new("orders", order.name, labels, chosen)
            .focus_handle(self.asks.clone())
            .on_choose(move |at, window, cx| {
                let _ = this.update(cx, |view, cx| view.choose_order(values[at], window, cx));
            });
        let field = own.then(|| {
            let input = Input::new(&self.fields.order)
                .aria_label(own_name)
                .appearance(false)
                .focus_ring(false)
                .px_0()
                .text_style(TextStyle::Identifier);
            let input = div()
                .keys_of_one_line(&self.fields.order, OneLine::Words)
                .child(input);
            let field = AskField::new("own-order", input)
                .focused(self.fields.order_has_focus(window, cx))
                .error(self.wrong_at(None));
            div().pt(u(dimension::SPACE_8)).child(field).child(
                div()
                    .pt(u(dimension::SPACE_8))
                    .child(RowText::new("own-order-about", order.own_about)),
            )
        });
        let asks = div().pt(u(dimension::SPACE_8)).child(rows).children(field);
        row.under(Unfolds::new("order-choices", asks))
            .stays_in_view(&self.scroll)
    }

    pub(super) fn unfold_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(order) = Facts::read(cx).page().order else {
            return;
        };
        let own = quick::is_own(&order.text);
        self.unfold(Step::Order { own }, window, cx);
        self.fields.order.update(cx, |input, cx| {
            input.set_value(order.text, window, cx);
        });
    }

    pub(super) fn choose_order(
        &mut self,
        choice: OrderChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = choice == OrderChoice::Own;
        self.step = Some(Step::Order { own });
        self.wrong = None;
        if own {
            self.fields
                .order
                .update(cx, |input, cx| input.focus(window, cx));
        } else {
            quick::choose_order(choice, cx);
            let text = choice.order().unwrap_or_default();
            self.fields
                .order
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        cx.notify();
    }

    /// Escape takes what was written too. If it is refused, the next one
    /// leaves without it.
    pub(super) fn leave_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_told = self.wrong.is_some();
        self.write_order(cx);
        if was_told || self.wrong.is_none() {
            self.back(window, cx);
        }
    }

    /// The order was `before` and is another one now. If it was not written
    /// here, the field and the choices follow it. What stood there would be
    /// written over it otherwise.
    pub(super) fn follow_the_order(
        &mut self,
        before: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Step::Order { own: was_own }) = self.step else {
            return;
        };
        let settings = SettingsStore::handle(cx);
        let now = settings.read(cx).get().auto_type_sequence.clone();
        let shown = self.fields.order.read(cx).value();
        if now == before || shown.trim() == now {
            return;
        }
        let own = quick::is_own(&now);
        self.step = Some(Step::Order { own });
        self.wrong = None;
        self.fields
            .order
            .update(cx, |input, cx| input.set_value(now, window, cx));
        if was_own && !own && self.fields.order_has_focus(window, cx) {
            window.focus(&self.asks, cx);
        }
    }

    /// What was written holds from Return on, or once the keyboard is
    /// somewhere else.
    pub(super) fn write_order(&mut self, cx: &mut Context<Self>) {
        if self.step != Some(Step::Order { own: true }) {
            return;
        }
        let text = self.fields.order.read(cx).value();
        self.wrong = quick::write_order(&text, cx).map(|note| super::Wrong {
            field: None,
            words: note.text,
        });
        cx.notify();
    }
}
