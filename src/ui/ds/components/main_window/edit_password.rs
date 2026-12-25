//! The password of an entry while it is edited, with the die that rolls a new
//! one.
//!
//! The field is hidden until somebody opens its eye, and a rolled password
//! stays hidden where the old one was. The die shows another side then, the
//! only sign that it is a new one. Whoever wants another kind of password
//! opens the rule at the end of the field, [`RuleList`].
//!
//! The field keeps no secret and makes none. The caller's input stands in it,
//! the one for a secret, which clears itself: seen while somebody types,
//! [`PasswordField::typed`], and under the dots before that,
//! [`PasswordField::waits`]. A shown password is a text until somebody goes
//! into the field, and only as a text it has its colors and takes a second
//! line.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, Keystroke, ParentElement as _, RenderOnce, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, StyledText, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::input::InputState;
use zeroize::Zeroizing;

use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::super::die::Die;
use super::EntryShape;
use super::control::{Press, QuietVerb, Tool, VerbSize, VerbTone, outside_ring};
use super::drop_list::{Hands, HangRoom, Hangs, cover, hang};
use super::edit_picks::Picks;
use super::edit_rule::{Hung, RuleHandler, RuleList, RulePick};
use super::editor::{
    CLOSE, Change, EditField, EditPart, FIELD, Framed, HiddenField, INSET, MakeInput, close_ring,
    ends, frame, sized,
};
use super::field_line::{DOT_GAP, DOTS, card_number, dots_with_room, secret_colors};
use super::name::{tip, wrapped};
use super::nodes::spoken;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::motion::{self, Input};
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// How many dots there are where twelve have no room.
const FEW: usize = 8;

/// What a secret that shows is made of.
#[derive(Clone, Copy, PartialEq)]
enum MadeOf {
    Characters,
    /// It breaks between them.
    Words,
    /// It breaks between its groups, and its digits stand apart from nothing.
    Number,
}

impl MadeOf {
    fn of(words: bool) -> Self {
        if words { Self::Words } else { Self::Characters }
    }
}

/// `secret` as it shows if it is a `number`.
fn as_number(
    secret: Zeroizing<String>,
    made_of: MadeOf,
    number: bool,
) -> (Zeroizing<String>, MadeOf) {
    if number {
        (card_number(&secret), MadeOf::Number)
    } else {
        (secret, made_of)
    }
}

/// A shown password with its colors.
fn shown_secret(secret: &str, made_of: MadeOf, colors: &ColorSet) -> Div {
    let number = made_of == MadeOf::Number;
    let line = |text: &str| {
        let marks = secret_colors(text, number, colors);
        StyledText::new(text.to_string()).with_highlights(marks)
    };
    div()
        .debug_selector(|| "fp-edit-secret".into())
        .w_full()
        .min_w(px(0.))
        .whitespace_normal()
        .text_style(TextStyle::Secret)
        .map(|this| {
            if made_of != MadeOf::Characters {
                // GPUI takes a hyphen for a part of a word, so each word is a
                // text of its own.
                let words = secret.split_inclusive(['-', ' ']).map(line);
                this.flex()
                    .flex_wrap()
                    .children(words.map(|word| div().max_w_full().child(word)))
            } else {
                this.child(line(secret))
            }
        })
}

/// What the field shows.
enum Shows {
    /// Twelve dots, for a picture.
    Hidden,
    /// Twelve dots over the caller's input, in which is nothing yet.
    Waits(Entity<InputState>, MakeInput),
    /// All of it.
    Secret(Zeroizing<String>, MadeOf),
    /// The caller's input, its state, and whether it shows what is typed.
    Typed(Entity<InputState>, MakeInput, bool),
    /// The same with nothing in it.
    Empty(Entity<InputState>, MakeInput),
}

/// Whether `key` changes a text: a letter, or what deletes one.
fn types(key: &Keystroke) -> bool {
    let held = key.modifiers;
    if held.platform || held.control || held.function {
        return false;
    }
    match key.key.as_str() {
        "backspace" | "delete" => true,
        "enter" | "tab" | "escape" => false,
        _ => key.key_char.is_some(),
    }
}

/// Keeps what builds the input until its name is known.
fn boxed<E: IntoElement>(make: impl FnOnce(SharedString) -> E + 'static) -> MakeInput {
    Box::new(move |name| make(name).into_any_element())
}

type EditHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type OpenHandler = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

/// The field for the password: hidden, shown, typed or empty, with its eye, the
/// die and the rule. Another secret, such as the number or the PIN of a card,
/// has the same field: without [`Self::on_roll`] and [`Self::on_open`] there is
/// no die and no rule. It has no `Debug`, so it cannot be printed with its
/// secret.
#[derive(IntoElement)]
pub struct PasswordField {
    id: ElementId,
    label: SharedString,
    shape: EntryShape,
    shows: Shows,
    dots: usize,
    width: Option<f32>,
    number: bool,
    assistive: bool,
    still: bool,
    wrong: bool,
    change: Change,
    tools: Vec<AnyElement>,
    menu: Option<Picks>,
    rule: Option<RuleList>,
    ringed: (bool, bool),
    room: Option<HangRoom>,
    focus: Option<FocusHandle>,
    eye_focus: Option<FocusHandle>,
    roll_focus: Option<FocusHandle>,
    rule_focus: Option<FocusHandle>,
    list_focus: Option<FocusHandle>,
    on_eye: Option<ClickHandler>,
    on_edit: Option<EditHandler>,
    on_clear: Option<EditHandler>,
    on_roll: Option<ClickHandler>,
    on_rule: Option<RuleHandler>,
    on_open: Option<OpenHandler>,
    hands: Hands,
}

impl PasswordField {
    /// A password that is hidden. `label` is the name of the field:
    /// "Password".
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        shape: EntryShape,
    ) -> Self {
        let label = label.into();
        assert!(!label.is_empty(), "a field needs a name");
        Self {
            id: id.into(),
            label,
            shape,
            shows: Shows::Hidden,
            dots: DOTS,
            width: None,
            number: false,
            assistive: false,
            still: false,
            wrong: false,
            change: Change::None,
            tools: Vec::new(),
            menu: None,
            rule: None,
            ringed: (false, false),
            room: None,
            focus: None,
            eye_focus: None,
            roll_focus: None,
            rule_focus: None,
            list_focus: None,
            on_eye: None,
            on_edit: None,
            on_clear: None,
            on_roll: None,
            on_rule: None,
            on_open: None,
            hands: Hands::default(),
        }
    }

    /// Shows the password, in as many lines as it takes. One `of_words` breaks
    /// between them. It is a text: whoever goes into the field gets an input,
    /// [`Self::on_edit`].
    pub fn revealed(mut self, secret: Zeroizing<String>, of_words: bool) -> Self {
        self.shows = Shows::Secret(secret, MadeOf::of(of_words));
        self
    }

    /// The password is hidden, and the caller's input waits under the dots
    /// with nothing in it. With the first letter, or the first half of one, it
    /// stands in their place. `make` builds the input, without an edge or a
    /// ring of its own, with the name VoiceOver reads for it.
    pub fn waits<E: IntoElement>(
        mut self,
        state: &Entity<InputState>,
        make: impl FnOnce(SharedString) -> E + 'static,
    ) -> Self {
        self.shows = Shows::Waits(state.clone(), boxed(make));
        self
    }

    /// Somebody types into the caller's input. `revealed` says whether it
    /// shows what is typed, and `make` builds it, see [`Self::waits`].
    pub fn typed<E: IntoElement>(
        mut self,
        state: &Entity<InputState>,
        revealed: bool,
        make: impl FnOnce(SharedString) -> E + 'static,
    ) -> Self {
        self.shows = Shows::Typed(state.clone(), boxed(make), revealed);
        self
    }

    /// There is no password yet. The input says in gray what to do, in the
    /// words of [`Self::empty_words`].
    pub fn empty<E: IntoElement>(
        mut self,
        state: &Entity<InputState>,
        make: impl FnOnce(SharedString) -> E + 'static,
    ) -> Self {
        self.shows = Shows::Empty(state.clone(), boxed(make));
        self
    }

    /// What an empty field says: "Type or roll", and in a narrow entry
    /// "Type", since the die beside it has its word there.
    pub fn empty_words(shape: EntryShape) -> SharedString {
        if shape.narrow() {
            tr!("main.password.empty_short")
        } else {
            tr!("main.password.empty")
        }
    }

    /// See [`HiddenField::dots`].
    pub fn dots(mut self, count: usize) -> Self {
        self.dots = count;
        self
    }

    /// See [`EditField::width`].
    pub fn width(mut self, points: f32) -> Self {
        self.width = Some(points);
        self
    }

    /// See [`FieldLine::number`](super::FieldLine::number). An input shows what
    /// is typed and no groups.
    pub fn number(mut self) -> Self {
        self.number = true;
        self
    }

    /// Whether VoiceOver is on. Only then a shown password is in the
    /// accessibility tree, where other apps could read it.
    pub fn assistive(mut self, on: bool) -> Self {
        self.assistive = on;
        self
    }

    /// For the entry of a production system, where nothing plays: the side of
    /// the die changes and does not roll.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    /// See [`EditField::wrong`]. A key for one-time codes can be.
    pub fn wrong(mut self, wrong: bool) -> Self {
        self.wrong = wrong;
        self
    }

    /// See [`EditField::tool`]. It stands behind the eye.
    pub fn tool(mut self, tool: Tool) -> Self {
        self.tools.push(tool.in_field().into_any_element());
        self
    }

    /// What can be done with the field, [`Picks::menu`]. It stands behind the
    /// eye.
    pub fn menu(mut self, menu: Picks) -> Self {
        self.menu = Some(menu);
        self
    }

    /// See [`EditField::changed`].
    pub fn changed(mut self, changed: bool) -> Self {
        self.change.added(changed);
        self
    }

    /// See [`EditField::on_undo`].
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }

    /// See [`EditField::undo_focus`].
    pub fn undo_focus(mut self, focus: FocusHandle) -> Self {
        self.change.arrow_has(focus);
        self
    }

    /// The focus of the eye, for the same reason.
    pub fn eye_focus(mut self, focus: FocusHandle) -> Self {
        self.eye_focus = Some(focus);
        self
    }

    /// The rule, while its list is open.
    pub fn rule(mut self, rule: Option<RuleList>) -> Self {
        self.rule = rule;
        self
    }

    /// The room the list may take under the entry. See [`HangRoom`].
    pub fn hangs_in(mut self, room: &HangRoom) -> Self {
        self.room = Some(room.clone());
        self
    }

    /// The focus handle of the field while the password shows as a text.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The focus handle of the die. The caller gives it the focus after a
    /// roll, so that Return rolls again.
    pub fn roll_focus(mut self, focus: FocusHandle) -> Self {
        self.roll_focus = Some(focus);
        self
    }

    /// The focus handles of the chevron and of the list it opens. The list
    /// gets the focus when it opens, and the chevron gets it back.
    pub fn rule_focus(mut self, chevron: FocusHandle, list: FocusHandle) -> Self {
        (self.rule_focus, self.list_focus) = (Some(chevron), Some(list));
        self
    }

    /// Draws the ring around the field without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed.0 = ringed;
        self
    }

    /// The same for the die.
    pub fn roll_ringed(mut self, ringed: bool) -> Self {
        self.ringed.1 = ringed;
        self
    }

    /// The eye shows and hides the password.
    pub fn on_eye(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_eye = Some(Rc::new(handler));
        self
    }

    /// Runs when somebody goes into a shown password. The caller puts its
    /// input in the place of the text and gives it the focus.
    pub fn on_edit(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_edit = Some(Rc::new(handler));
        self
    }

    /// Runs when somebody deletes a hidden password, which leaves nothing.
    pub fn on_clear(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }

    /// Makes a new password. It runs before the die is thrown.
    pub fn on_roll(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_roll = Some(Rc::new(handler));
        self
    }

    /// Runs for every change of the rule. Each makes a new password, and the
    /// die shows another side.
    pub fn on_rule(mut self, handler: impl Fn(RulePick, &mut Window, &mut App) + 'static) -> Self {
        self.on_rule = Some(Rc::new(handler));
        self
    }

    /// Runs when the list of the rule is to open, with the row its mark starts
    /// on, and with nothing when it is to close. `start` is
    /// [`RuleList::start`].
    pub fn on_open(
        mut self,
        start: usize,
        handler: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        let handler = Rc::new(handler);
        self.on_open = Some(Rc::new(move |open, window, cx| {
            handler(open.map(|_| start), window, cx)
        }));
        self
    }

    /// Runs when the mark in the list goes to another row.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.hands.on_move = Some(Rc::new(handler));
        self
    }

    /// The eye, which every field has that is not empty.
    fn eye(&self) -> Option<Tool> {
        let shown = match &self.shows {
            Shows::Hidden | Shows::Waits(..) => false,
            Shows::Secret(..) => true,
            Shows::Typed(_, _, revealed) => *revealed,
            Shows::Empty(..) => return None,
        };
        let handler = self.on_eye.clone()?;
        let field = &self.label;
        let (icon, name) = if shown {
            (FpIcon::EyeOff, tr!("main.field.hide", field = field))
        } else {
            (FpIcon::Eye, tr!("main.field.show", field = field))
        };
        let tool = Tool::new((self.id.clone(), "eye"), icon, name)
            .in_field()
            .on_click(move |event, window, cx| handler(event, window, cx));
        Some(match &self.eye_focus {
            Some(focus) => tool.focus_handle(focus.clone()),
            None => tool,
        })
    }

    /// The die with its word. In a narrow entry the word goes once there is a
    /// password, which needs the room.
    fn roll(&self, window: &mut Window, cx: &mut App) -> Option<Stateful<Div>> {
        let handler = self.on_roll.clone()?;
        let colors = cx.ds().colors;
        let die = window.use_keyed_state((self.id.clone(), "die"), cx, |_, _| Die::default());
        let face = die.read(cx).face();
        let empty = matches!(self.shows, Shows::Empty(..));
        let wordless = self.shape.narrow() && !empty;
        let still = self.still;
        let name = tr!("action.generate_password.label");
        let mut press = Press::new((self.id.clone(), "roll"), name.clone())
            .focus(self.roll_focus.clone())
            .handler(Some(Rc::new(move |click, window, cx| {
                handler(click, window, cx);
                let input = if still {
                    Input::Keyboard
                } else {
                    motion::input_of(click)
                };
                die.update(cx, |die, cx| {
                    die.roll(input, cx);
                    cx.notify();
                });
            })));
        // After a roll the keyboard is here and not in the field, so the ring
        // says so, also after a click.
        let focused = press.focus_or_own(window, cx).is_focused(window) || self.ringed.1;
        let hover = colors.bg_entry_hover.hsla;
        let (pad, after) = if wordless {
            (dimension::SPACE_4, dimension::SPACE_6)
        } else {
            (7., dimension::SPACE_4)
        };
        // The chevron belongs to the die and stands close. A margin of its own
        // that is less than nothing would take the width from both: GPUI lays
        // out what holds them as if they had none.
        let after = if self.on_open.is_some() {
            after - dimension::SPACE_4
        } else {
            after
        };
        let body = div()
            .debug_selector(|| "fp-roll".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_6))
            .h(u(dimension::HEIGHT_CONTROL_SM))
            .px(u(pad))
            .ml(u(dimension::SPACE_4))
            .mr(u(after))
            .rounded(px(dimension::RADIUS_MD))
            .whitespace_nowrap()
            .text_style(TextStyle::RowTitle)
            .text_color(colors.text_primary.hsla)
            .hover(move |style| style.bg(hover))
            .child(face)
            .children((!wordless).then(|| tr!("main.password.roll")));
        let (button, _) = press.make(body, window, cx);
        let button = spoken(
            button
                .active(|style| style.opacity(PRESSED_OPACITY))
                .when(wordless, |this| this.tooltip(tip(name))),
        )
        .children(focused.then(|| close_ring(colors.focus_ring.hsla, dimension::RADIUS_MD, 0.)));
        Some(button)
    }

    /// The chevron that opens the rule.
    fn chevron(&self, open: bool, window: &mut Window, cx: &mut App) -> Option<Stateful<Div>> {
        let handler = self.on_open.clone()?;
        let colors = cx.ds().colors;
        let name = tr!("main.password.rule");
        let press = Press::new((self.id.clone(), "rule"), name.clone())
            .focus(self.rule_focus.clone())
            .handler(Some(Rc::new(move |_, window, cx| {
                handler((!open).then_some(0), window, cx)
            })));
        let hover = colors.bg_entry_hover.hsla;
        let body = div()
            .debug_selector(|| "fp-rule".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(u(20.))
            .h(u(dimension::HEIGHT_CONTROL_SM))
            .rounded(px(dimension::RADIUS_MD))
            .when(open, |this| this.bg(hover))
            .hover(move |style| style.bg(hover))
            .child(
                glyph(FpIcon::ChevronDown, IconSize::Chip12).text_color(colors.text_secondary.hsla),
            );
        let (button, ringed) = press.make(body, window, cx);
        let button = spoken(
            button
                .active(|style| style.opacity(PRESSED_OPACITY))
                .aria_expanded(open)
                .when(!open, |this| this.tooltip(tip(name))),
        )
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))))
        .children(open.then(cover));
        Some(button)
    }

    /// A shown password with its colors.
    fn secret(
        &self,
        secret: &str,
        made_of: MadeOf,
        tools: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let colors = cx.ds().colors;
        let shown = shown_secret(secret, made_of, colors).py(u(dimension::SPACE_4));
        // Not the role of a password: VoiceOver reads nothing but dots from
        // that, and the eye is open.
        let mut press = Press::new(self.id.clone(), self.label.clone())
            .acts_as(Role::TextInput)
            .focus(self.focus.clone());
        press.description = self.change.says(self.wrong);
        let focus = press.focus_or_own(window, cx);
        let focused = focus.is_focused(window);
        let edits = self.on_edit.clone().map(|handler| (handler, focus.clone()));
        if let Some(handler) = self.on_edit.clone() {
            if focused {
                // Also with Tab: a field somebody is in is one they can type
                // in. The focus may have gone on until then, such as to a
                // question.
                let handler = handler.clone();
                window.defer(cx, move |window, cx| {
                    if focus.is_focused(window) && window.is_window_active() {
                        handler(window, cx);
                    }
                });
            }
            press.handler = Some(Rc::new(move |_, window, cx| handler(window, cx)));
        }
        let says = self
            .assistive
            .then(|| SharedString::from(secret.to_string()));
        let body = div()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .child(shown);
        let (body, _) = press.make(body, window, cx);
        let body = spoken(
            body.cursor_text()
                .when_some(says, |this, says| this.aria_value(says)),
        )
        // Fast hands type before the input is there, which takes a frame. The
        // key goes to that input and to nothing else: a question may come up
        // before it does, and a space would answer it.
        .when_some(edits, |this, (handler, text)| {
            this.on_key_down(move |press: &KeyDownEvent, window, cx| {
                if !types(&press.keystroke) {
                    return;
                }
                cx.stop_propagation();
                handler(window, cx);
                let Some(input) = window.focused(cx).filter(|input| *input != text) else {
                    return;
                };
                let key = press.keystroke.clone();
                window.defer(cx, move |window, cx| {
                    if input.is_focused(window) && window.is_window_active() {
                        window.dispatch_keystroke(key, cx);
                    }
                });
            })
        });
        let framed = Framed {
            focused: focused || self.ringed.0,
            wrong: self.wrong,
            ..Framed::default()
        };
        let undo = self.change.tool(&self.id, &self.label);
        frame(framed, cx)
            .flex_1()
            .child(body)
            .children(ends(&self.id, undo, tools))
    }
}

impl EditPart for PasswordField {
    fn is_changed(&self) -> bool {
        self.change.is_some()
    }

    fn fills(&self) -> bool {
        self.width.is_none()
    }

    fn placed(mut self, _: EntryShape, alone: bool) -> Self {
        self.width = self.width.filter(|_| !alone);
        self
    }
}

impl PasswordField {
    /// The dots, over the input that waits.
    fn hidden(
        self,
        ringed: bool,
        tools: Vec<AnyElement>,
        input: Option<(Entity<InputState>, MakeInput)>,
    ) -> HiddenField {
        let mut field = HiddenField::new(self.id, self.label)
            .dots(self.dots)
            .change(self.change)
            .wrong(self.wrong)
            .ringed(ringed)
            .placed(self.shape, false);
        if let Some((state, make)) = input {
            field = field.input(state, make);
        }
        if let Some(handler) = self.on_clear {
            field = field.on_clear(handler);
        }
        tools.into_iter().fold(field, HiddenField::end)
    }

    /// The rule under the field, at its right end.
    fn list(&self, rule: RuleList, window: &mut Window, cx: &mut App) -> Div {
        let id: ElementId = (self.id.clone(), "list").into();
        // The die is the sign that there is a new password, here too.
        let die = window.use_keyed_state((self.id.clone(), "die"), cx, |_, _| Die::default());
        let on_pick = self.on_rule.clone().map(|handler| -> RuleHandler {
            Rc::new(move |pick, window, cx| {
                handler(pick, window, cx);
                die.update(cx, |die, cx| {
                    die.roll(Input::Keyboard, cx);
                    cx.notify();
                });
            })
        });
        let mut hands = self.hands.clone();
        if let Some(handler) = self.on_open.clone() {
            hands.on_close = Some(Rc::new(move |window, cx| handler(None, window, cx)));
        }
        let hung = Hung {
            id,
            focus: self.list_focus.clone(),
            on_pick,
            hands,
        };
        let list = rule.build(hung, window, cx);
        // Never wider than the column, which starts so far before the field.
        let before = if self.shape.stacked() {
            0.
        } else {
            self.shape.label() + self.shape.gap() - INSET
        };
        let below = dimension::SPACE_6;
        // The field may have taken a second line.
        div().absolute().left_0().right_0().bottom_0().child(hang(
            list,
            Hangs::Across(before),
            below,
            self.room.as_ref(),
        ))
    }
}

impl RenderOnce for PasswordField {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rule = self.rule.take();
        let eye = self.eye().map(IntoElement::into_any_element);
        let mut own = std::mem::take(&mut self.tools);
        let menu = self.menu.take().and_then(|menu| {
            let dots = menu.chevron(&self.id, &self.label).in_field();
            own.insert(0, dots.into_any_element());
            let below = Some(dimension::SPACE_6);
            menu.list(&self.id, self.label.clone(), None, below, window, cx)
        });
        let roll = self.roll(window, cx).map(IntoElement::into_any_element);
        let chevron = self.chevron(rule.is_some(), window, cx);
        let chevron = chevron.map(IntoElement::into_any_element);
        let tools: Vec<AnyElement> = eye
            .into_iter()
            .chain(own)
            .chain(roll)
            .chain(chevron)
            .collect();
        let list = rule.map(|rule| self.list(rule, window, cx));
        let ringed = self.ringed.0;
        let width = self.width;
        let shows = match std::mem::replace(&mut self.shows, Shows::Hidden) {
            // Nobody may have said yet that there is a letter: the first half
            // of one is no change.
            Shows::Waits(state, make) if !state.read(cx).value().is_empty() => {
                Shows::Typed(state, make, false)
            }
            shows => shows,
        };
        let field = match shows {
            Shows::Secret(secret, made_of) => {
                let (secret, made_of) = as_number(secret, made_of, self.number);
                self.secret(&secret, made_of, tools, window, cx)
                    .into_any_element()
            }
            Shows::Hidden => self.hidden(ringed, tools, None).into_any_element(),
            Shows::Waits(state, make) => {
                let input = Some((state, make));
                self.hidden(ringed, tools, input).into_any_element()
            }
            Shows::Typed(state, make, _) | Shows::Empty(state, make) => {
                let input = make(self.change.named(self.label.clone(), self.wrong));
                let field = EditField::framing(self.id, self.label, input, Some(&state))
                    .wrong(self.wrong)
                    .change(self.change)
                    .ringed(ringed)
                    .secret();
                let field = tools.into_iter().fold(field, EditField::end);
                field.into_any_element()
            }
        };
        div()
            .debug_selector(|| "fp-edit-password".into())
            .relative()
            .flex()
            .map(|this| match width {
                Some(_) => sized(this, width),
                None => this.flex_1().min_w(px(0.)),
            })
            .child(field)
            .children(list)
            // The field may have taken a second line.
            .children(menu.map(|menu| div().absolute().left_0().right_0().bottom_0().child(menu)))
    }
}

/// The value that was saved elsewhere while the same field was changed here,
/// under its field. A secret is hidden and has an eye of its own.
#[derive(IntoElement)]
pub struct OtherVersion {
    id: ElementId,
    shape: EntryShape,
    words: SharedString,
    field: SharedString,
    /// The value, if it is no secret.
    open: Option<SharedString>,
    secret: Option<(Zeroizing<String>, MadeOf)>,
    number: bool,
    assistive: bool,
    on_eye: Option<ClickHandler>,
    take: QuietVerb,
    alone: bool,
    last: bool,
}

impl OtherVersion {
    /// `words` says when it was saved: "From 10:41". `field` is what the field
    /// is called, and `take` puts it in the place of the own one.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
        field: impl Into<SharedString>,
        take: QuietVerb,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            words: words.into(),
            field: field.into(),
            open: None,
            secret: None,
            number: false,
            assistive: false,
            on_eye: None,
            take: take.size(VerbSize::Field).tone(VerbTone::Primary),
            alone: false,
            last: false,
        }
    }

    /// No sentence stands under it, so it keeps the room to the next line
    /// itself.
    pub fn last(mut self) -> Self {
        self.last = true;
        self
    }

    /// The value is no secret, and there are no dots: a user, an address. It
    /// is empty where `words` say everything.
    pub fn open(mut self, value: impl Into<SharedString>) -> Self {
        self.open = Some(value.into());
        self
    }

    /// See [`PasswordField::revealed`].
    pub fn revealed(mut self, secret: Zeroizing<String>, of_words: bool) -> Self {
        self.secret = Some((secret, MadeOf::of(of_words)));
        self
    }

    /// See [`PasswordField::number`].
    pub fn number(mut self) -> Self {
        self.number = true;
        self
    }

    /// See [`PasswordField::assistive`].
    pub fn assistive(mut self, on: bool) -> Self {
        self.assistive = on;
        self
    }

    pub fn on_eye(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_eye = Some(Rc::new(handler));
        self
    }
}

/// Beside a label of its own, where the field it is about stands in the head of
/// the entry: the name, the folder.
impl EditPart for OtherVersion {
    fn is_changed(&self) -> bool {
        true
    }

    fn placed(mut self, _: EntryShape, _: bool) -> Self {
        self.alone = true;
        self
    }
}

impl RenderOnce for OtherVersion {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let number = self.number;
        self.secret = self
            .secret
            .map(|(secret, made_of)| as_number(secret, made_of, number));
        let secret_shows = self.secret.is_some();
        let opens = self.open.as_ref().is_some_and(|value| !value.is_empty());
        // "Removed elsewhere", with no value beside it.
        let only_words = self.open.is_some() && !opens;
        // "Password, from 10:41" is what the eye shows.
        let name = format!("{}, {}", self.field, self.words);
        let state = if self.secret.is_some() || self.open.is_some() {
            name.clone()
        } else {
            format!("{name}, {}", tr!("a11y.hidden"))
        };
        let says = self
            .secret
            .as_ref()
            .filter(|_| self.assistive)
            .map(|(secret, _)| SharedString::from(secret.as_str().to_string()))
            .or_else(|| self.open.clone().filter(|value| !value.is_empty()));
        let on_eye = self.on_eye.filter(|_| self.open.is_none());
        let eye = on_eye.map(|handler| {
            let (icon, words) = if self.secret.is_some() {
                (FpIcon::EyeOff, tr!("main.field.hide", field = name))
            } else {
                (FpIcon::Eye, tr!("main.field.show", field = name))
            };
            Tool::new((self.id.clone(), "eye"), icon, words)
                .in_field()
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let shown = match (&self.secret, self.open) {
            (_, Some(value)) => div()
                .debug_selector(|| "fp-other-open".into())
                .min_w(px(0.))
                .text_style(TextStyle::Body)
                .text_color(colors.text_primary.hsla)
                .child(wrapped(value)),
            (Some((secret, made_of)), _) => shown_secret(secret, *made_of, colors),
            _ if shape.stacked() => dots_with_room(FEW, 3., colors),
            _ if shape.narrow() => dots_with_room(DOTS, CLOSE, colors),
            _ => dots_with_room(DOTS, DOT_GAP, colors),
        };
        let before = if shape.stacked() {
            dimension::SPACE_6
        } else if shape.narrow() {
            dimension::SPACE_8
        } else {
            14.
        };
        let value = spoken(
            div()
                .id(self.id.clone())
                .role(Role::Label)
                .aria_label(state)
                .when_some(says, |this, says| this.aria_value(says)),
        )
        .flex()
        .flex_1()
        .min_w(px(0.))
        .items_center()
        // The words stand beside the first line of a long value.
        .when(opens, |this| this.items_start())
        .child(
            div()
                .debug_selector(|| "fp-other-words".into())
                .map(|this| {
                    if only_words {
                        this.flex_1().min_w(px(0.))
                    } else {
                        this.flex_none()
                    }
                })
                .pr(u(before))
                .text_style(TextStyle::Callout)
                .when(opens, |this| {
                    this.line_height(u(TextStyle::Body.line_height()))
                })
                .font_features(tabular_figures())
                .text_color(colors.text_secondary.hsla)
                .child(self.words),
        )
        .children((!only_words).then(|| div().flex().flex_1().min_w(px(0.)).child(shown)));
        // Beside narrow labels there is no room for all of it, so the verb
        // stands below, with its word on the axis. Under a label there is
        // enough for a few dots and not for a value.
        let is_read = secret_shows || opens || only_words;
        let below = shape.narrow() && (!shape.stacked() || is_read);
        let take = self.take.in_shape(shape);
        let row = div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_2))
            .min_h(u(if self.alone { FIELD } else { 26. }))
            .child(value)
            .children(eye);
        div()
            .debug_selector(|| "fp-other-version".into())
            .map(|this| match (self.alone, self.last) {
                (true, _) => this.flex_auto().min_w(px(0.)),
                (_, true) => this.mt(u(dimension::SPACE_2)).mb(u(5.)),
                // What a sentence under it has over it belongs to a field.
                _ => this.mt(u(dimension::SPACE_2)).mb(u(-3.)),
            })
            .pl(px(INSET))
            .map(|this| {
                if below {
                    let take = div().flex().ml(u(-dimension::SPACE_8)).child(take);
                    return this.child(row).child(take);
                }
                // The verb ends with the field: its surface reaches further.
                this.when(!shape.narrow(), |this| this.mr(u(-dimension::SPACE_2)))
                    .child(row.child(take))
            })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{
        AppContext as _, EntityInputHandler as _, Focusable as _, Modifiers, TestAppContext,
        VisualTestContext,
    };
    use gpui_component::input::{Input, InputEvent};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::edit_rule::RuleKind;
    use super::super::editor::EditLine;
    use super::super::nodes::heard;
    use super::*;

    const SECRET: &str = "vT4-hq9_Rw7mLc2+Zx8d";

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn field(id: &'static str, shape: EntryShape) -> PasswordField {
        PasswordField::new(id, "Password", shape)
            .on_eye(|_, _, _| {})
            .on_roll(|_, _, _| {})
            .on_open(0, |_, _, _| {})
    }

    /// The state of an input that a test builds in its window and reads later.
    type Kept = Rc<RefCell<Option<Entity<InputState>>>>;

    fn typed(kept: &Kept, value: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
        let mut kept = kept.borrow_mut();
        kept.get_or_insert_with(|| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()))
        })
        .clone()
    }

    fn secret(secret: &str) -> Zeroizing<String> {
        Zeroizing::new(secret.to_string())
    }

    /// The eye, the die with its word and the chevron are in the field and
    /// beside the dots, whatever the entry is wide.
    #[gpui::test]
    fn the_tools_stay_in_the_field(cx: &mut TestAppContext) {
        for (step, width) in [(EntryStep::Full, 455.), (EntryStep::Narrow, 252.)] {
            let shape = EntryShape::of(step);
            let cx = probe::window(cx, move |_, _| {
                let field = field("p", shape).on_undo(|_, _, _| {});
                div()
                    .w(px(width))
                    .child(div().flex().child(field))
                    .into_any_element()
            });
            let mut at = |name: &'static str| cx.debug_bounds(name).expect(name);
            let field = at("fp-edit-field");
            let [dots, roll, rule] = ["fp-field-dots", "fp-roll", "fp-rule"].map(&mut at);
            assert_eq!(field.size.width, px(width));
            assert!(dots.right() < roll.left(), "{step:?}");
            assert!(roll.right() < rule.left(), "{step:?}");
            assert!(rule.right() < field.right(), "{step:?}: {rule:?}");
        }
    }

    /// The die has its word where there is room: beside a password in a wide
    /// entry, and in every empty field, which says "Type" only for that.
    #[gpui::test]
    fn the_word_of_the_die_gives_way(cx: &mut TestAppContext) {
        let mut wide = |step, empty: bool| {
            let kept = Kept::default();
            let cx = probe::window(cx, move |window, cx| {
                let field = field("p", EntryShape::of(step));
                let field = if empty {
                    field.empty(&typed(&kept, "", window, cx), |_| div())
                } else {
                    field
                };
                div().w(px(500.)).flex().child(field).into_any_element()
            });
            let die = cx.debug_bounds("fp-roll").expect("the die");
            die.size.width > px(50.)
        };
        assert!(wide(EntryStep::Full, false));
        assert!(!wide(EntryStep::Narrow, false));
        assert!(wide(EntryStep::Full, true));
        assert!(wide(EntryStep::Narrow, true));
        let words = |step| PasswordField::empty_words(EntryShape::of(step));
        assert_eq!(&*words(EntryStep::Full), "Type or roll");
        assert_eq!(&*words(EntryStep::Narrow), "Type");
    }

    /// The eye is named after what it does next. An empty field has nothing to
    /// show and no eye, and the die says what it does without its word.
    #[gpui::test]
    fn the_tools_have_names(cx: &mut TestAppContext) {
        let mut names = |build: fn(PasswordField, &Entity<InputState>) -> PasswordField| {
            let kept = Kept::default();
            let said = heard::of(cx, move |window, cx| {
                let state = typed(&kept, "", window, cx);
                let field = build(field("p", EntryShape::of(EntryStep::Narrow)), &state);
                div().w(px(300.)).flex().child(field).into_any_element()
            });
            let buttons = said
                .into_iter()
                .filter(|node| node.role == Role::Button && !node.name.starts_with("Password"));
            // In the order they are built in, the eye last.
            buttons.map(|node| node.name).collect::<Vec<_>>()
        };
        let (roll, rule) = ("Roll a new password", "Rule for new passwords");
        assert_eq!(names(|field, _| field), [roll, rule, "Show Password"]);
        assert_eq!(
            names(|field, _| field.revealed(secret(SECRET), false)),
            [roll, rule, "Hide Password"]
        );
        assert_eq!(
            names(|field, state| field.typed(state, true, |_| div())),
            [roll, rule, "Hide Password"]
        );
        assert_eq!(
            names(|field, state| field.empty(state, |_| div())),
            [roll, rule]
        );
    }

    /// The security code of a card has the same field as a password, as small
    /// as it is told to be, with the eye, and with no die and no rule. One in a
    /// line of its own keeps its size too.
    #[gpui::test]
    fn another_secret_has_a_small_field_and_no_die(cx: &mut TestAppContext) {
        let code = |shape| {
            PasswordField::new("code", "Code", shape)
                .on_eye(|_, _, _| {})
                .on_undo(|_, _, _| {})
                .dots(3)
                .width(114.)
        };
        for (step, width) in [(EntryStep::Full, 628.), (EntryStep::Narrow, 360.)] {
            let shape = EntryShape::of(step);
            let mut fields = Vec::new();
            for shown in [false, true] {
                let cx = probe::window(cx, move |_, _| {
                    let code = if shown {
                        code(shape).revealed(secret("123"), true)
                    } else {
                        code(shape)
                    };
                    let line = EditLine::new(shape, "Code").field(code);
                    div().w(u(width)).child(line).into_any_element()
                });
                let field = cx.debug_bounds("fp-edit-field").expect("the field");
                let rem = cx.update(|window, _| window.rem_size());
                let off = field.size.width - u(114.).to_pixels(rem);
                assert!(off.abs() < px(1.), "{step:?}: {field:?}");
                assert!(cx.debug_bounds("fp-roll").is_none());
                assert!(cx.debug_bounds("fp-rule").is_none());
                fields.push(field);
            }
            assert_eq!(fields[0], fields[1], "nothing moves when it shows");
        }
        let said = heard::of(cx, move |_, _| {
            code(EntryShape::of(EntryStep::Full)).into_any_element()
        });
        assert_eq!(
            heard::names(&said),
            [
                "Code, hidden, changed",
                "Take this change back: Code",
                "Show Code"
            ]
        );
    }

    /// The number of a card shows in groups of four, for the eye and for
    /// VoiceOver, also the one that was saved elsewhere.
    #[gpui::test]
    fn the_number_of_a_card_shows_in_groups(cx: &mut TestAppContext) {
        const NUMBER: &str = "0000111122223333";
        let said = heard::of(cx, |_, _| {
            let shape = EntryShape::of(EntryStep::Full);
            let take = QuietVerb::new("take", "Take it").on_click(|_, _, _| {});
            div()
                .child(
                    PasswordField::new("number", "Card number", shape)
                        .number()
                        .revealed(secret(NUMBER), false)
                        .assistive(true),
                )
                .child(
                    OtherVersion::new("other", shape, "From 10:41", "Card number", take)
                        .number()
                        .revealed(secret(NUMBER), false)
                        .assistive(true),
                )
                .into_any_element()
        });
        let values = said.iter().map(|node| node.value.as_str());
        let values: Vec<_> = values.filter(|value| !value.is_empty()).collect();
        assert_eq!(values, ["0000 1111 2222 3333"; 2]);
    }

    /// The field asks the input it stands around for the focus, so its ring
    /// comes and goes with it.
    #[gpui::test]
    fn the_ring_follows_the_input(cx: &mut TestAppContext) {
        for empty in [false, true] {
            let kept = Kept::default();
            let state = kept.clone();
            let cx = probe::window(cx, move |window, cx| {
                let state = typed(&kept, "", window, cx);
                let input = Input::new(&state);
                let field = field("p", EntryShape::of(EntryStep::Full));
                let field = if empty {
                    field.empty(&state, |_| input)
                } else {
                    field.typed(&state, true, |_| input)
                };
                div().w(px(500.)).flex().child(field).into_any_element()
            });
            assert!(cx.debug_bounds("fp-focus-ring").is_none(), "{empty}");
            cx.update(|window, cx| {
                let state = state.borrow().clone().expect("the input");
                window.focus(&state.focus_handle(cx), cx);
            });
            draw(cx);
            assert!(cx.debug_bounds("fp-focus-ring").is_some(), "{empty}");
        }
    }

    /// A hidden password in a window, with the focus in it: the state of the
    /// input under the dots, and what the field and the input have told.
    fn waiting(
        cx: &mut TestAppContext,
    ) -> (
        &mut VisualTestContext,
        Entity<InputState>,
        Rc<RefCell<Vec<&'static str>>>,
    ) {
        let told: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        let (kept, log) = (Kept::default(), told.clone());
        let state = kept.clone();
        let cx = probe::window(cx, move |window, cx| {
            let state = typed(&kept, "", window, cx);
            let (input, log) = (Input::new(&state), log.clone());
            let field = field("p", EntryShape::default())
                .waits(&state, |name| input.aria_label(name))
                .on_clear(move |_, _| log.borrow_mut().push("cleared"));
            let field = div().w(px(500.)).flex().child(field);
            div().p(px(20.)).child(field).into_any_element()
        });
        let state = state.borrow().clone().expect("the input");
        let log = told.clone();
        cx.update(|_, cx| {
            cx.subscribe(&state, move |_, event: &InputEvent, _| {
                if matches!(event, InputEvent::Change) {
                    log.borrow_mut().push("changed");
                }
            })
            .detach();
        });
        let dots = cx.debug_bounds("fp-field-dots").expect("the dots");
        cx.simulate_click(dots.center(), Modifiers::default());
        let inside = cx.update(|window, cx| state.focus_handle(cx).is_focused(window));
        assert!(inside, "a press on the dots goes into the field");
        (cx, state, told)
    }

    fn hidden(cx: &mut VisualTestContext) -> bool {
        draw(cx);
        cx.debug_bounds("fp-field-dots").is_some()
    }

    /// The first letter somebody types over the dots takes their place, and
    /// the next ones follow it.
    #[gpui::test]
    fn typing_over_the_dots_replaces_them(cx: &mut TestAppContext) {
        let (cx, state, told) = waiting(cx);
        assert!(hidden(cx));
        cx.simulate_input("k");
        assert!(!hidden(cx));
        cx.simulate_input("K");
        let value = cx.update(|_, cx| state.read(cx).value());
        assert_eq!(&*value, "kK");
        assert_eq!(*told.borrow(), ["changed", "changed"]);
    }

    /// A letter of two keys, such as a circumflex and an a, begins with the
    /// first of them: it shows in the place of the dots, and nothing has
    /// changed yet. Whoever takes it back has their password as it was.
    #[gpui::test]
    fn half_a_letter_changes_nothing(cx: &mut TestAppContext) {
        let (cx, state, told) = waiting(cx);
        let half = |cx: &mut VisualTestContext, letter: &str| {
            cx.update(|window, cx| {
                state.update(cx, |state, cx| {
                    state.replace_and_mark_text_in_range(None, letter, None, window, cx);
                });
            });
        };
        half(cx, "^");
        assert!(!hidden(cx), "somebody sees what they type");
        half(cx, "");
        assert!(hidden(cx));
        assert!(told.borrow().is_empty());

        half(cx, "^");
        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.replace_text_in_range(None, "\u{e2}", window, cx);
            });
        });
        assert!(!hidden(cx));
        let value = cx.update(|_, cx| state.read(cx).value());
        assert_eq!(&*value, "\u{e2}");
        assert_eq!(*told.borrow(), ["changed"]);
    }

    /// Every key that deletes something deletes all of a hidden password, and
    /// no other key does. Once there is a letter they are the input's again.
    #[gpui::test]
    fn deleting_the_dots_leaves_nothing(cx: &mut TestAppContext) {
        let (cx, state, told) = waiting(cx);
        let keys = [
            "backspace",
            "delete",
            "cmd-backspace",
            "alt-backspace",
            "alt-delete",
        ];
        for (at, key) in keys.into_iter().enumerate() {
            cx.simulate_keystrokes(key);
            assert_eq!(*told.borrow(), vec!["cleared"; at + 1], "{key}");
        }
        for key in [
            "left", "right", "cmd-a", "cmd-c", "cmd-z", "enter", "escape",
        ] {
            cx.simulate_keystrokes(key);
        }
        // A Return that nobody takes is typed, and the input drops it.
        told.borrow_mut().retain(|told| *told == "cleared");
        assert_eq!(told.borrow().len(), keys.len());
        assert!(hidden(cx));
        cx.simulate_input("k");
        cx.simulate_keystrokes("backspace");
        assert_eq!(told.borrow()[keys.len()..], ["changed", "changed"]);
        assert!(cx.update(|_, cx| state.read(cx).value()).is_empty());
    }

    /// The input under the dots is the one node of the field: VoiceOver reads
    /// that the password is hidden, and that it changed.
    #[gpui::test]
    fn the_input_says_that_the_password_is_hidden(cx: &mut TestAppContext) {
        let named = Rc::new(RefCell::new(Vec::new()));
        for shows in 0..3 {
            let (kept, named) = (Kept::default(), named.clone());
            let said = heard::of(cx, move |window, cx| {
                let state = typed(&kept, "", window, cx);
                let named = named.clone();
                let make = move |name: SharedString| {
                    named.borrow_mut().push(name.to_string());
                    div()
                };
                let field = PasswordField::new("p", "Password", EntryShape::default())
                    .on_undo(|_, _, _| {});
                let field = match shows {
                    0 => field.waits(&state, make),
                    1 => field.typed(&state, false, make),
                    _ => field.empty(&state, make),
                };
                field.into_any_element()
            });
            assert_eq!(heard::names(&said), ["Take this change back: Password"]);
        }
        let mut named = named.borrow().clone();
        named.dedup();
        assert_eq!(named, ["Password, hidden, changed", "Password, changed"]);
    }

    /// Other apps can read the accessibility tree, so a shown password is in it
    /// only while VoiceOver is on, and a hidden one never.
    #[gpui::test]
    fn a_secret_is_in_the_tree_for_voiceover_only(cx: &mut TestAppContext) {
        for (assistive, shown, inside) in [
            (false, true, false),
            (true, true, true),
            (true, false, false),
        ] {
            let said = heard::of(cx, move |_, _| {
                let shape = EntryShape::default();
                let field = field("p", shape).assistive(assistive);
                let take = QuietVerb::new("take", "Take this one");
                let other = OtherVersion::new("other", shape, "From 10:41", "Password", take)
                    .assistive(assistive)
                    .on_eye(|_, _, _| {});
                let (field, other) = if shown {
                    (
                        field.revealed(secret(SECRET), false),
                        other.revealed(secret(SECRET), false),
                    )
                } else {
                    (field, other)
                };
                div()
                    .w(px(500.))
                    .child(div().flex().child(field))
                    .child(other)
                    .into_any_element()
            });
            let found = said
                .iter()
                .filter(|node| node.texts().iter().any(|text| text.contains(SECRET)))
                .count();
            let want = if inside { 2 } else { 0 };
            assert_eq!(found, want, "assistive: {assistive}, shown: {shown}");
        }
    }

    /// A shown password is a text. Whoever goes into it, with a press or with
    /// Tab, gets the caller's input in its place.
    #[gpui::test]
    fn going_into_a_shown_password_edits_it(cx: &mut TestAppContext) {
        let edits = Rc::new(RefCell::new(0));
        let focus = cx.update(|cx| cx.focus_handle());
        let (kept, handle) = (edits.clone(), focus.clone());
        let cx = probe::window(cx, move |_, _| {
            let kept = kept.clone();
            let field = field("p", EntryShape::default())
                .revealed(secret(SECRET), false)
                .focus_handle(handle.clone())
                .on_edit(move |_, _| *kept.borrow_mut() += 1);
            div()
                .p(px(20.))
                .w(px(500.))
                .flex()
                .child(field)
                .into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let shown = cx.debug_bounds("fp-edit-secret").expect("the password");
        cx.simulate_click(shown.center(), Modifiers::default());
        assert!(*edits.borrow() > 0, "a press");
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        edits.replace(0);
        cx.update(|window, cx| window.focus(&focus, cx));
        draw(cx);
        cx.run_until_parked();
        assert!(*edits.borrow() > 0, "the focus");
    }

    /// A shown password with the caller's input that takes its place, as the
    /// window does it.
    fn shown_until_edited<'a>(
        cx: &'a mut TestAppContext,
        focus: &FocusHandle,
    ) -> (Entity<InputState>, &'a mut VisualTestContext) {
        let edits = Rc::new(std::cell::Cell::new(false));
        let kept = Kept::default();
        let (state, handle) = (kept.clone(), focus.clone());
        let cx = probe::window(cx, move |window, cx| {
            let state = typed(&state, SECRET, window, cx);
            let field = field("p", EntryShape::default());
            let field = if edits.get() {
                let input = Input::new(&state);
                field.typed(&state, true, |_| input)
            } else {
                let edits = edits.clone();
                field
                    .revealed(secret(SECRET), false)
                    .focus_handle(handle.clone())
                    .on_edit(move |window, cx| {
                        edits.set(true);
                        // The cursor stands behind what is put in.
                        state.update(cx, |state, cx| state.set_value(SECRET, window, cx));
                        window.focus(&state.focus_handle(cx), cx);
                    })
            };
            let field = div().p(px(20.)).w(px(500.)).flex().child(field);
            field.into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let state = kept.borrow().clone().expect("the input");
        (state, cx)
    }

    /// The input comes a frame after the focus, and fast hands type before.
    #[gpui::test]
    fn the_first_letter_after_tab_is_typed(cx: &mut TestAppContext) {
        for (key, becomes) in [
            ("x", format!("{SECRET}x")),
            ("backspace", SECRET[..SECRET.len() - 1].to_string()),
            ("cmd-c", SECRET.to_string()),
            ("cmd-backspace", SECRET.to_string()),
        ] {
            let focus = cx.update(|cx| cx.focus_handle());
            let (state, cx) = shown_until_edited(cx, &focus);
            cx.update(|window, cx| {
                window.focus(&focus, cx);
                let key = Keystroke::parse(key).expect("a key");
                window.dispatch_keystroke(key, cx);
            });
            cx.run_until_parked();
            let value = cx.update(|_, cx| state.read(cx).value().to_string());
            assert_eq!(value, becomes, "{key}");
        }
    }

    /// The second letter can come before the next frame as well. Both are
    /// typed, in their order.
    #[gpui::test]
    fn two_quick_letters_after_tab_are_typed(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let (state, cx) = shown_until_edited(cx, &focus);
        cx.update(|window, cx| window.focus(&focus, cx));
        for key in ["a", "b"] {
            cx.update(|window, cx| {
                let key = Keystroke::parse(key).expect("a key");
                window.dispatch_keystroke(key, cx);
            });
        }
        let value = cx.update(|_, cx| state.read(cx).value().to_string());
        assert_eq!(value, format!("{SECRET}ab"));
    }

    /// The key that is sent on to the input is for nothing else. A question
    /// that has the focus by then does not get it.
    #[gpui::test]
    fn a_key_that_is_sent_on_answers_nothing(cx: &mut TestAppContext) {
        let [focus, question, input] = cx.update(|cx| [(); 3].map(|()| cx.focus_handle()));
        let heard = Rc::new(std::cell::Cell::new(0));
        let (hears, text, asks) = (heard.clone(), focus.clone(), question.clone());
        let cx = probe::window(cx, move |_, _| {
            let (hears, input, comes) = (hears.clone(), input.clone(), asks.clone());
            let other = div()
                .size(px(20.))
                .track_focus(&asks)
                .on_key_down(move |_, _, _| hears.set(hears.get() + 1));
            let field = field("p", EntryShape::default())
                .revealed(secret(SECRET), false)
                .focus_handle(text.clone())
                .on_edit(move |window, cx| {
                    window.focus(&input, cx);
                    let comes = comes.clone();
                    window.defer(cx, move |window, cx| window.focus(&comes, cx));
                });
            let field = div().w(px(500.)).flex().child(field);
            div().child(other).child(field).into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.focus(&focus, cx);
            let key = Keystroke::parse("space").expect("a key");
            window.dispatch_keystroke(key, cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|window, _| question.is_focused(window)));
        assert_eq!(heard.get(), 0);
    }

    /// With nowhere to go the key is not sent round and round.
    #[gpui::test]
    fn a_key_without_an_input_ends(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let text = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            let field = field("p", EntryShape::default())
                .revealed(secret(SECRET), false)
                .focus_handle(text.clone())
                .on_edit(|_, _| {});
            div().w(px(500.)).flex().child(field).into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.focus(&focus, cx);
            let key = Keystroke::parse("x").expect("a key");
            window.dispatch_keystroke(key, cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|window, _| focus.is_focused(window)));
    }

    /// A question that comes up in the same moment has the focus then, and a
    /// window in the background has nobody who goes into a field.
    #[gpui::test]
    fn only_who_is_still_there_goes_into_the_password(cx: &mut TestAppContext) {
        for (goes_on, active, inside) in [
            (false, true, true),
            (true, true, false),
            (false, false, false),
        ] {
            let [focus, question] = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
            let (state, cx) = shown_until_edited(cx, &focus);
            if !active {
                cx.deactivate_window();
            }
            cx.update(|window, cx| {
                window.focus(&focus, cx);
                window.draw(cx).clear(cx);
                if goes_on {
                    window.focus(&question, cx);
                }
            });
            cx.run_until_parked();
            let is_in = cx.update(|window, cx| state.focus_handle(cx).is_focused(window));
            assert_eq!(is_in, inside, "goes on: {goes_on}, active: {active}");
        }
    }

    /// Whoever hears the field hears that its value is not right, with the
    /// eye open and shut. A password that shows is a text: from the role of a
    /// password VoiceOver reads dots.
    #[gpui::test]
    fn a_wrong_secret_says_so(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let field = |id| field(id, EntryShape::default()).wrong(true);
            div()
                .child(field("a"))
                .child(field("b").revealed(secret(SECRET), false))
                .into_any_element()
        });
        let fields = said.iter().filter(|node| node.name.starts_with("Password"));
        let fields: Vec<_> = fields
            .map(|node| (node.role, &*node.name, &*node.description))
            .collect();
        assert_eq!(
            fields,
            [
                (Role::PasswordInput, "Password, hidden, not right yet", ""),
                (Role::TextInput, "Password", "not right yet"),
            ]
        );
    }

    /// A password of words breaks between them, and one without breaks where
    /// the line ends. Both stay in the field.
    #[gpui::test]
    fn a_long_password_takes_two_lines(cx: &mut TestAppContext) {
        for (at, (text, of_words)) in [("tulip-shelf-moon-boat-owl-lamp", true), (SECRET, false)]
            .into_iter()
            .enumerate()
        {
            let cx = probe::window(cx, move |_, _| {
                let shape = EntryShape::of(EntryStep::Narrow);
                let field = field("p", shape).revealed(secret(text), of_words);
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(330.))
                    .flex()
                    .child(field)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the field");
            let shown = cx.debug_bounds("fp-edit-secret").expect("the password");
            let roll = cx.debug_bounds("fp-roll").expect("the die");
            let line = cx.update(|window, _| u(20.).to_pixels(window.rem_size()));
            assert!(shown.size.height >= line * 2., "number {at}: {shown:?}");
            assert!(shown.right() <= roll.left(), "number {at}");
            assert!(shown.bottom() <= whole.bottom(), "number {at}");
        }
    }

    /// Return on the die rolls again and again, and so does a press. The
    /// caller has the new password before the die is thrown.
    #[gpui::test]
    fn the_die_rolls(cx: &mut TestAppContext) {
        let rolls = Rc::new(RefCell::new(0));
        let focus = cx.update(|cx| cx.focus_handle());
        let (kept, handle) = (rolls.clone(), focus.clone());
        let cx = probe::window(cx, move |_, _| {
            let kept = kept.clone();
            let field = PasswordField::new("p", "Password", EntryShape::default())
                .roll_focus(handle.clone())
                .on_roll(move |_, _, _| *kept.borrow_mut() += 1);
            div().w(px(500.)).flex().child(field).into_any_element()
        });
        cx.update(|window, cx| window.focus(&focus, cx));
        draw(cx);
        assert!(cx.debug_bounds("fp-focus-ring").is_some(), "the die has it");
        heard::press(cx, "enter");
        heard::press(cx, "enter");
        let die = cx.debug_bounds("fp-roll").expect("the die");
        cx.simulate_click(die.center(), Modifiers::default());
        assert_eq!(*rolls.borrow(), 3);
    }

    /// Whether the die asks for frames after a press on it, which it does
    /// while it hops.
    fn hops(cx: &mut TestAppContext, still: bool, click: bool, reduced: bool) -> bool {
        let focus = cx.update(|cx| {
            cx.set_reduce_motion(reduced);
            cx.focus_handle()
        });
        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            let field = PasswordField::new("p", "Password", EntryShape::default())
                .still(still)
                .roll_focus(handle.clone())
                .on_roll(|_, _, _| {});
            div().w(px(500.)).flex().child(field).into_any_element()
        });
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&focus, cx);
        });
        cx.run_until_parked();
        if click {
            let die = cx.debug_bounds("fp-roll").expect("the die");
            cx.simulate_click(die.center(), Modifiers::default());
        } else {
            heard::press(cx, "enter");
        }
        cx.run_until_parked();
        let hops = cx.update(|window, cx| window.simulate_next_frame(cx)) > 0;
        cx.deactivate_window();
        hops
    }

    /// The die hops for a press with the pointer. On a production system, for a
    /// key and with Reduce Motion only its side changes.
    #[gpui::test]
    fn the_die_is_still_near_production(cx: &mut TestAppContext) {
        assert!(hops(cx, false, true, false));
        assert!(!hops(cx, true, true, false), "production");
        assert!(!hops(cx, false, false, false), "a key");
        assert!(!hops(cx, false, true, true), "Reduce Motion");
    }

    /// The list of the rule ends with the field and stays in the column.
    #[gpui::test]
    fn the_list_hangs_under_the_field(cx: &mut TestAppContext) {
        for (step, width) in [(EntryStep::Full, 455.), (EntryStep::Narrow, 252.)] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let shape = EntryShape::of(step);
                let rule = RuleList::new(RuleKind::Mixed, 20, 0).says("Strong.");
                let field = field("p", shape).rule(Some(rule));
                div()
                    .pl(px(shape.label() + shape.gap()))
                    .child(div().w(px(width)).flex().child(field))
                    .into_any_element()
            });
            let field = cx.debug_bounds("fp-edit-field").expect("the field");
            let list = cx.debug_bounds("fp-drop-list").expect("the list");
            assert!(
                (list.right() - field.right()).abs() < px(1.),
                "{step:?}: {list:?}"
            );
            assert_eq!(
                list.top() - field.bottom(),
                px(dimension::SPACE_6),
                "{step:?}"
            );
            // It never starts left of the column.
            assert!(list.left() >= px(0.), "{step:?}: {list:?}");
        }
    }

    /// A value that is no secret stands there openly, and there is no eye.
    #[gpui::test]
    fn the_other_version_of_a_user(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let take = QuietVerb::new("take", "Take this one").on_click(|_, _, _| {});
            OtherVersion::new("other", EntryShape::default(), "From 10:41", "User", take)
                .open("mira@example.org")
                .on_eye(|_, _, _| {})
                .into_any_element()
        });
        let names = heard::names(&said);
        assert!(names.contains(&"User, From 10:41"), "{names:?}");
        assert!(
            !names.iter().any(|name| name.starts_with("Show")),
            "{names:?}"
        );
        let read = said.iter().flat_map(|node| node.texts());
        let read: Vec<_> = read.collect();
        assert!(read.iter().any(|text| text.contains("mira@")), "{read:?}");
    }

    /// The other version says when it is from and that it is hidden, its eye
    /// what it shows, and the verb takes it. A narrow entry has the verb below,
    /// on the axis.
    #[gpui::test]
    fn the_other_version(cx: &mut TestAppContext) {
        let other = |step| {
            let take = QuietVerb::new("take", "Take this one").on_click(|_, _, _| {});
            OtherVersion::new(
                "other",
                EntryShape::of(step),
                "From 10:41",
                "Password",
                take,
            )
            .on_eye(|_, _, _| {})
        };
        let said = heard::of(cx, move |_, _| other(EntryStep::Full).into_any_element());
        let names = heard::names(&said);
        for name in [
            "Password, From 10:41, hidden",
            "Show Password, From 10:41",
            "Take this one",
        ] {
            assert!(names.contains(&name), "{names:?}");
        }
        for (step, width, below) in [
            (EntryStep::Full, 455., false),
            (EntryStep::Narrow, 252., true),
            (EntryStep::Stacked, 330., false),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                div().w(px(width)).child(other(step)).into_any_element()
            });
            let line = cx.debug_bounds("fp-other-version").expect("the line");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            let at = px(INSET - dimension::SPACE_8);
            assert_eq!(
                (verb.left() - line.left() - at).abs() < px(1.),
                below,
                "{step:?}"
            );
            assert_eq!(verb.top() > line.top() + px(20.), below, "{step:?}");
        }
    }

    /// Where a label stands over its field, a value to read has a line for
    /// itself. Beside the verb it would break after a few letters.
    #[gpui::test]
    fn a_value_does_not_share_the_little_room(cx: &mut TestAppContext) {
        for shown in [false, true] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let take = QuietVerb::new("take", "Take the other version").on_click(|_, _, _| {});
                let shape = EntryShape::of(EntryStep::Stacked);
                let other = OtherVersion::new("other", shape, "Elsewhere", "Name", take);
                let other = if shown {
                    other.revealed(secret(SECRET), false)
                } else {
                    other.open("Harbor savings bank")
                };
                div().w(px(300.)).child(other).into_any_element()
            });
            let line = cx.debug_bounds("fp-other-version").expect("the line");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(verb.top() > line.top() + px(20.), "shown: {shown}");
        }
    }

    /// A value may take several lines. The words stand beside the first.
    #[gpui::test]
    fn the_words_stand_beside_the_first_line(cx: &mut TestAppContext) {
        for (at, value) in [
            "Harbor",
            "administration.harbor-street@example.org and more",
        ]
        .into_iter()
        .enumerate()
        {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let take = QuietVerb::new("take", "Take the other version").on_click(|_, _, _| {});
                let shape = EntryShape::of(EntryStep::Narrow);
                let other = OtherVersion::new("other", shape, "Elsewhere", "Name", take);
                let other = other.open(value);
                div().w(px(252.)).child(other).into_any_element()
            });
            let words = cx.debug_bounds("fp-other-words").expect("the words");
            let open = cx.debug_bounds("fp-other-open").expect("the value");
            assert!((words.top() - open.top()).abs() < px(1.), "number {at}");
            assert_eq!(open.size.height > words.size.height * 1.5, value.len() > 9);
        }
    }

    /// "Removed elsewhere" has no value beside it. The words may take the whole
    /// line, and the verb is under them where they need it.
    #[gpui::test]
    fn words_without_a_value_push_nothing_out(cx: &mut TestAppContext) {
        for (step, width) in [
            (EntryStep::Full, 455.),
            (EntryStep::Narrow, 252.),
            (EntryStep::Stacked, 298.),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(15.));
                let take = QuietVerb::new("take", "Auch hier entfernen").on_click(|_, _, _| {});
                let words = "Anderswo entfernt, um 10:41";
                let shape = EntryShape::of(step);
                let other = OtherVersion::new("other", shape, words, "Name", take).open("");
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(width))
                    .child(other)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the room");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(verb.right() <= whole.right() + px(3.), "{step:?}: {verb:?}");
            assert!(verb.bottom() <= whole.bottom() + px(3.), "{step:?}");
            let words = cx.debug_bounds("fp-other-words").expect("the words");
            assert!(words.right() <= whole.right(), "{step:?}: {words:?}");
            assert!(!words.intersects(&verb), "{step:?}: {words:?} {verb:?}");
        }
    }
}
