//! The inputs of the form, one for each field somebody can type in.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _, Pixels,
    SharedString, Subscription, Window, px,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use zeroize::{Zeroize as _, Zeroizing};

use super::{Editor, Key, MainView, dates};
use crate::app::editor::{EditKind, FormField, month_text, needs_a_name};
use crate::app::kinds::{KEY_ROLE, KEY_SID, KEY_SSID, is_secret};
use crate::i18n::current_language;
use crate::keepass::EntryField;
use crate::launch::sap::KEY_HOST;
use crate::platform::{key_repeat, last_picture};
use crate::tr;
use crate::ui::ds::components::{OneLine, fits_one_line, forget_refused_paste};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::widgets::secret_input::SecretInput;

/// The room a field keeps from the edges of the entry when it is brought into
/// view.
const CLEAR: f32 = 24.;

/// The rows of the notes at least, and of an entry that is a note, and how
/// far both grow before they scroll.
const ROWS: usize = 2;
const ROWS_ALONE: usize = 9;
const ROWS_MOST: usize = 40;

/// What somebody types into, or what opens a list.
pub(super) enum Body {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Pick(FocusHandle),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Line,
    Area(usize),
    Pick,
}

/// What was put into an input. The input can show it in another way: one of a
/// single line has no breaks.
#[derive(Default)]
struct Put {
    text: Zeroizing<String>,
    shown: Zeroizing<String>,
    /// What stood in the input when it was last looked at. Only what differs
    /// from this did somebody type.
    seen: Zeroizing<String>,
}

/// The focus of what stands at the end of a field. The field is drawn in
/// another way once somebody left it, or its eye was opened, and whoever is on
/// one of these stays there.
#[derive(Clone)]
pub(super) struct Ends {
    /// What opens its list or its menu.
    pub list: FocusHandle,
    pub undo: FocusHandle,
    pub eye: FocusHandle,
    /// The cross that takes the field away.
    pub remove: FocusHandle,
}

impl Ends {
    fn new(cx: &App) -> Self {
        let [list, undo, eye, remove] = std::array::from_fn(|_| cx.focus_handle());
        Self {
            list,
            undo,
            eye,
            remove,
        }
    }
}

/// One field that can have the cursor.
pub(super) struct FieldBox {
    pub key: Key,
    /// For the ids of its elements.
    pub id: usize,
    pub body: Body,
    pub ends: Ends,
    /// That of a secret of several lines while its eye is open. It is a text
    /// then, and no input is drawn.
    pub text: FocusHandle,
    sort: Sort,
    /// It holds a secret, so its input is empty unless somebody is in it.
    pub secret: bool,
    /// The input of a secret has had something in it since somebody went in.
    has_text: bool,
    put: Put,
    /// Where the caret was when its field was last brought into view.
    caret: usize,
    /// Where the field was drawn last.
    pub seen: Rc<Cell<Option<Bounds<Pixels>>>>,
    _events: Vec<Subscription>,
}

impl FieldBox {
    fn new(
        key: Key,
        id: usize,
        sort: Sort,
        secret: bool,
        ends: Ends,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let text = cx.focus_handle();
        let (body, mut events) = match sort {
            Sort::Line => {
                let state = cx.new(|cx| InputState::new(window, cx).masked(secret));
                if secret {
                    SecretInput::made_masked(&state, cx);
                }
                let events = cx.subscribe_in(&state, window, move |main, _, event, window, cx| {
                    main.box_told(id, event, window, cx);
                });
                (Body::Line(state), vec![events])
            }
            Sort::Area(rows) => {
                let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(rows, ROWS_MOST));
                let events = cx.subscribe_in(&state, window, move |main, _, event, window, cx| {
                    main.box_told(id, event, window, cx);
                });
                // The arrow keys move the caret out of view, and only the
                // input knows.
                let moves = cx.observe(&state, move |main, state, cx| {
                    let caret = state.read(cx).cursor();
                    main.caret_is_at(id, caret);
                });
                (Body::Area(state), vec![events, moves])
            }
            Sort::Pick => {
                let focus = cx.focus_handle();
                let enters = cx.on_focus(&focus, window, move |main, _, cx| {
                    main.gets_the_focus(id, cx);
                });
                (Body::Pick(focus), vec![enters])
            }
        };
        if secret {
            events.push(cx.on_focus(&text, window, move |main, _, cx| {
                main.gets_the_focus(id, cx);
            }));
        }
        Self {
            key,
            id,
            body,
            ends,
            text,
            sort,
            secret,
            has_text: false,
            put: Put::default(),
            caret: 0,
            seen: Rc::default(),
            _events: events,
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.body {
            Body::Line(state) => state.focus_handle(cx),
            Body::Area(state) => state.focus_handle(cx),
            Body::Pick(focus) => focus.clone(),
        }
    }

    /// Somebody has begun to type another secret, if only the first half of a
    /// letter.
    pub fn has_text(&self, cx: &App) -> bool {
        self.has_text || !self.typed(cx).is_empty()
    }

    /// The input of a field of one line.
    pub fn line(&self) -> Option<&Entity<InputState>> {
        match &self.body {
            Body::Line(state) => Some(state),
            _ => None,
        }
    }

    /// What stands in the input now.
    fn typed(&self, cx: &App) -> Zeroizing<String> {
        let text = match &self.body {
            Body::Line(state) => state.read(cx).value(),
            Body::Area(state) => state.read(cx).value(),
            Body::Pick(_) => SharedString::default(),
        };
        Zeroizing::new(text.to_string())
    }

    fn put(&mut self, text: &str, window: &mut Window, cx: &mut App) {
        match &self.body {
            Body::Line(state) => {
                // A secret with more than one line does not come here.
                let holds = match &self.key {
                    Key::Field(FormField::Entry(EntryField::Url)) => OneLine::Link,
                    _ => OneLine::Words,
                };
                let value = holds.shows(text).to_string();
                state.update(cx, |state, cx| state.set_value(value, window, cx));
                forget_refused_paste(state, cx);
            }
            Body::Area(state) => {
                let value = text.to_string();
                state.update(cx, |state, cx| state.set_value(value, window, cx));
            }
            Body::Pick(_) => {}
        }
        let shown = self.typed(cx);
        self.put = Put {
            text: Zeroizing::new(text.to_string()),
            seen: shown.clone(),
            shown,
        };
    }

    /// Whether somebody has typed something that nobody has looked at yet.
    pub fn is_typed_in(&self, cx: &App) -> bool {
        *self.typed(cx) != *self.put.seen
    }

    /// What the input stands for: the text that was put into it as long as it
    /// shows that, and otherwise what somebody typed.
    pub fn means(&self, cx: &App) -> Zeroizing<String> {
        let typed = self.typed(cx);
        if *typed == *self.put.shown {
            self.put.text.clone()
        } else {
            typed
        }
    }

    fn say_in_gray(&self, words: SharedString, window: &mut Window, cx: &mut App) {
        match &self.body {
            Body::Line(state) if *state.read(cx).presentation().placeholder() != words => {
                state.update(cx, |state, cx| state.set_placeholder(words, window, cx));
            }
            _ => {}
        }
    }
}

impl Editor {
    /// The form goes. The frame on the screen holds its inputs until the next
    /// one is drawn, and a window in the Dock draws none. An input that gets a
    /// text from here also forgets what ⌘Z would bring back.
    pub(in crate::ui::windows::main) fn empty(&mut self, window: &mut Window, cx: &mut App) {
        for field in &mut self.boxes {
            field.put("", window, cx);
        }
        self.folder_search
            .update(cx, |search, cx| search.set_value("", window, cx));
    }

    pub(super) fn at(&self, key: &Key) -> Option<&FieldBox> {
        self.boxes.iter().find(|field| field.key == *key)
    }

    pub(super) fn has(&self, key: &Key) -> bool {
        self.at(key).is_some()
    }

    fn at_mut(&mut self, key: &Key) -> Option<&mut FieldBox> {
        self.boxes.iter_mut().find(|field| field.key == *key)
    }

    /// Every field of the page that can have the cursor, in its order.
    fn wanted(&self) -> Vec<(Key, Sort, bool)> {
        let mut wanted = vec![(EntryField::Title.into(), Sort::Line, false)];
        for shown in self.lines.iter().flatten() {
            if let Some(number) = shown.number {
                wanted.push((Key::OwnName(number), Sort::Line, false));
                let key = Key::OwnValue(number);
                let secret = self.is_hidden(&key);
                // A line would lose the breaks.
                let sort = if !secret && !fits_one_line(&self.text(&key)) {
                    Sort::Area(1)
                } else {
                    Sort::Line
                };
                wanted.push((key, sort, secret));
                continue;
            }
            let field = &shown.slot.field;
            let sort = match field {
                FormField::File(_) | FormField::Kind => continue,
                FormField::ConnectWith => Sort::Pick,
                FormField::Entry(EntryField::Extra(name)) if name == KEY_ROLE => Sort::Pick,
                FormField::Entry(EntryField::Notes) => Sort::Area(match self.session.kind() {
                    EditKind::Note => ROWS_ALONE,
                    _ => ROWS,
                }),
                _ => Sort::Line,
            };
            let key = Key::Field(field.clone());
            let secret = sort == Sort::Line && self.is_hidden(&key);
            wanted.push((key, sort, secret));
        }
        wanted
    }

    /// Whether a field is hidden until its eye is opened.
    pub(super) fn is_secret(&self, key: &Key) -> bool {
        let extras = &self.session.fields().custom_fields;
        match key {
            Key::Field(FormField::Entry(EntryField::Password | EntryField::OneTimeCode)) => true,
            Key::Field(field @ FormField::Entry(EntryField::Extra(_))) => {
                self.session.shows_dots(field) || self.has_no_eye(key)
            }
            Key::OwnValue(number) => {
                let extra = self.row(*number).and_then(|row| extras.get(row));
                extra.is_some_and(|extra| extra.protected)
            }
            _ => false,
        }
    }

    /// Whether a field is as much a secret as a password and shows all the
    /// same: the number of a card, which somebody compares with the card in
    /// their hand.
    pub(super) fn has_no_eye(&self, key: &Key) -> bool {
        let Key::Field(field @ FormField::Entry(EntryField::Extra(name))) = key else {
            return false;
        };
        is_secret(name) && !self.session.shows_dots(field)
    }

    /// Whether the text of a secret can be seen. Behind another window none
    /// can.
    pub(super) fn shows(&self, key: &Key) -> bool {
        !self.covered && (self.has_an_open_eye(key) || self.has_no_eye(key))
    }

    /// Whether the eye of a field is open: somebody opened it, or the list of
    /// the rule shows the password it has just made.
    fn has_an_open_eye(&self, key: &Key) -> bool {
        self.shown.as_ref() == Some(key)
            || self.made_in_the_list && *key == EntryField::Password.into()
    }

    /// Whether the field has dots as it is now. A key for one-time codes can
    /// be seen while it is typed. Once somebody has left it, it is under dots
    /// like a password, also when it is not right yet.
    fn is_hidden(&self, key: &Key) -> bool {
        let code = Key::from(EntryField::OneTimeCode);
        if *key != code {
            return self.is_secret(key);
        }
        if self.cursor.as_ref() == Some(key) {
            return self.at(key).is_some_and(|field| field.secret);
        }
        !self.text(key).is_empty()
    }

    /// The inputs the page needs now, those that were there with what they
    /// have. Then each shows what the form has.
    pub(super) fn renew_boxes(&mut self, window: &mut Window, cx: &mut Context<MainView>) {
        // What a field was like decides whether it is hidden.
        let wanted = self.wanted();
        let mut before = std::mem::take(&mut self.boxes);
        for (key, sort, secret) in wanted {
            let known = before
                .iter()
                .position(|field| field.key == key && field.sort == sort && field.secret == secret);
            let field = match known {
                Some(at) => before.remove(at),
                None => {
                    self.numbers += 1;
                    // The same field with another input.
                    let same = before.iter().find(|field| field.key == key);
                    let ends = same.map(|field| field.ends.clone());
                    let ends = ends.unwrap_or_else(|| Ends::new(cx));
                    FieldBox::new(key, self.numbers, sort, secret, ends, window, cx)
                }
            };
            self.boxes.push(field);
        }
        // The frame on the screen holds these until the next one is drawn. The
        // form has what was in them, and hears nothing from them any more.
        for field in &mut before {
            field.put("", window, cx);
        }
        for at in 0..self.boxes.len() {
            let text = self.text(&self.boxes[at].key);
            let field = &mut self.boxes[at];
            // Somebody is in the middle of a letter.
            if field.is_typed_in(cx) && field.focus_handle(cx).is_focused(window) {
                continue;
            }
            let typed = field.means(cx);
            if *typed == *text {
                continue;
            }
            if !field.secret {
                field.put(&text, window, cx);
            } else if field.has_text || !typed.is_empty() {
                // Another secret took the place of the one that was typed.
                field.put("", window, cx);
                field.has_text = false;
                let key = &self.boxes[at].key;
                self.replaced = self.replaced.take().filter(|(known, _)| known != key);
            }
        }
    }

    /// What stands in gray in the empty fields.
    pub(super) fn say_in_gray(
        &mut self,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) {
        self.narrow = Some(narrow);
        for field in &self.boxes {
            let words = self.gray(&field.key, narrow);
            field.say_in_gray(words, window, cx);
        }
    }

    fn gray(&self, key: &Key, narrow: bool) -> SharedString {
        let Key::Field(field) = key else {
            return match key {
                Key::OwnName(_) => tr!("main.edit.field_name_empty"),
                _ => SharedString::default(),
            };
        };
        if let Some(proposed) = self.session.proposed(field) {
            return proposed.into();
        }
        let is_login = self.session.kind() == EditKind::Login;
        match field {
            FormField::Entry(EntryField::Title) => tr!("main.edit.name"),
            FormField::Entry(EntryField::Url) if is_login => tr!("main.edit.website_empty"),
            FormField::Entry(EntryField::Username) if is_login => tr!("main.edit.user_empty"),
            FormField::Entry(EntryField::Password) if narrow => tr!("main.password.empty_short"),
            FormField::Entry(EntryField::Password) => tr!("main.password.empty"),
            FormField::Entry(EntryField::OneTimeCode) if narrow => {
                tr!("main.edit.key_empty_short")
            }
            FormField::Entry(EntryField::OneTimeCode) => tr!("main.edit.key_empty"),
            FormField::Entry(EntryField::Extra(name)) if name == KEY_HOST => {
                tr!("entry.sap.server_empty")
            }
            FormField::Entry(EntryField::Extra(name)) if name == KEY_SSID => {
                tr!("main.edit.network_empty")
            }
            _ => SharedString::default(),
        }
    }

    // ------------------------------------------------------------ typing --

    /// Takes over what stands in the input `id` now.
    pub(super) fn take_from(&mut self, id: usize, window: &mut Window, cx: &mut Context<MainView>) {
        let Some(at) = self.boxes.iter().position(|field| field.id == id) else {
            return;
        };
        // What the input made of a value by itself is nobody's change.
        if !self.boxes[at].is_typed_in(cx) {
            return;
        }
        self.boxes[at].put.seen = self.boxes[at].typed(cx);
        let text = self.boxes[at].means(cx);
        let key = self.boxes[at].key.clone();
        if self.boxes[at].secret {
            if !self.boxes[at].has_text {
                self.replaces(&key);
            }
            self.boxes[at].has_text = !text.is_empty();
        }
        if *self.text(&key) == *text {
            return;
        }
        self.write(&key, &text);
        // The model keeps the digits of a port, and an SID in capitals.
        let kept = match &key {
            Key::Field(FormField::Port) => true,
            Key::Field(FormField::Entry(EntryField::Extra(name))) => name == KEY_SID,
            _ => false,
        };
        if kept && let Some(state) = self.boxes[at].line().cloned() {
            let now = self.text(&key);
            if *now != *text {
                put_beside_the_cursor(&state, &text, &now, window, cx);
                self.boxes[at].put.seen = self.boxes[at].typed(cx);
            }
        }
        // An address brings its port along, and a new port takes the old one
        // out of the address.
        match &key {
            Key::Field(FormField::Address) => self.show_again(FormField::Port, window, cx),
            Key::Field(FormField::Port) => self.show_again(FormField::Address, window, cx),
            _ => {}
        }
        self.is_changed_by_hand();
        self.rolled_last = false;
        if key == EntryField::Password.into() {
            self.before_roll = None;
        }
        // What is right by now says so at once. What went wrong waits until
        // the cursor leaves.
        let judged = std::mem::take(&mut self.judged);
        self.judged = judged
            .into_iter()
            .filter(|judged| *judged != key || self.is_wrong(judged))
            .collect();
    }

    /// The cursor left a field, or the form changed in another way than by
    /// typing, such as with a throw of the die. A paste that a secret did not
    /// take is no news any more.
    pub(super) fn pastes_are_past(&self, cx: &mut App) {
        for state in self.boxes.iter().filter_map(FieldBox::line) {
            forget_refused_paste(state, cx);
        }
    }

    /// Somebody begins to replace the secret in `key`. It is the one that comes
    /// back, whatever they try in its place: once it is gone the field is
    /// empty, and nothing is no secret to go back to.
    fn replaces(&mut self, key: &Key) {
        let secret = self.text(key);
        if !secret.is_empty() {
            self.replaced = Some((key.clone(), secret));
        }
    }

    /// Puts what the form has for `field` into its input, if that is not there
    /// already.
    fn show_again(&mut self, field: FormField, window: &mut Window, cx: &mut Context<MainView>) {
        let key = Key::Field(field);
        let now = self.text(&key);
        if let Some(field) = self.at_mut(&key)
            && *field.means(cx) != *now
        {
            field.put(&now, window, cx);
        }
    }

    /// Writes `text` into the form.
    pub(super) fn write(&mut self, key: &Key, text: &str) {
        let extra = |editor: &Self, number| {
            let row = editor.row(number)?;
            Some((row, editor.session.fields().custom_fields.get(row)?.clone()))
        };
        match key {
            Key::Field(FormField::Entry(EntryField::Expires)) if !self.has_month() => {
                self.write_date(text);
            }
            Key::Field(field) => {
                let rows = |editor: &Self| -> Vec<String> {
                    let extras = editor.session.fields().custom_fields.iter();
                    extras.map(|extra| extra.key.clone()).collect()
                };
                let before = rows(self);
                self.session.set_text(field.clone(), text);
                // An extra field that is empty is none, and the rows below
                // move up.
                if rows(self).len() < before.len()
                    && let FormField::Entry(EntryField::Extra(name)) = field
                    && let Some(gone) = before.iter().position(|row| row == name)
                {
                    for own in self.own.iter_mut().filter(|own| own.row > gone) {
                        own.row -= 1;
                    }
                }
            }
            Key::OwnName(number) => {
                if let Some((row, mut field)) = extra(self, *number) {
                    field.key = text.to_string();
                    self.session.set_extra(row, field);
                    for own in self.own.iter_mut().filter(|own| own.number == *number) {
                        own.name = text.to_string();
                    }
                }
            }
            Key::OwnValue(number) => {
                if let Some((row, mut field)) = extra(self, *number) {
                    field.value.zeroize();
                    field.value = text.to_string();
                    self.session.set_extra(row, field);
                }
            }
        }
    }

    fn write_date(&mut self, text: &str) {
        self.odd_date = None;
        if text.trim().is_empty() {
            self.session.set_valid_until(None);
        } else if let Some(day) = dates::day(text, current_language()) {
            self.session.set_valid_until(Some(day));
        } else {
            self.odd_date = Some(Zeroizing::new(text.to_string()));
        }
    }

    /// Whether something in the field has to be put right before a save.
    pub(super) fn is_wrong(&self, key: &Key) -> bool {
        match key {
            Key::Field(FormField::Entry(EntryField::Expires)) if !self.has_month() => {
                self.odd_date.is_some()
            }
            Key::Field(FormField::Entry(field)) => self.session.wrong(field).is_some(),
            Key::Field(_) | Key::OwnValue(_) => false,
            Key::OwnName(number) => {
                let row = self.row(*number);
                let extras = &self.session.fields().custom_fields;
                let extra = row.and_then(|row| extras.get(row));
                extra.is_some_and(needs_a_name)
            }
        }
    }

    pub(super) fn judge(&mut self, key: &Key) {
        if self.is_wrong(key) && !self.judged.contains(key) {
            self.judged.push(key.clone());
        }
    }

    /// The inputs that still have a secret although nobody is in them. An input
    /// hears with the next frame that the keyboard has come or gone, so it
    /// hears nothing when both happen before that.
    fn passed(&self, window: &Window, cx: &App) -> Vec<usize> {
        let secrets = self.boxes.iter().filter(|field| field.secret);
        let passed = secrets.filter(|field| {
            self.cursor.as_ref() != Some(&field.key)
                && !field.focus_handle(cx).is_focused(window)
                && field.has_text(cx)
        });
        passed.map(|field| field.id).collect()
    }

    /// The cursor leaves the input `id`.
    fn leave(&mut self, id: usize, window: &mut Window, cx: &mut Context<MainView>) {
        // A letter of two keys that never got its second one stands in the
        // input, and nobody was told.
        self.take_from(id, window, cx);
        let Some(at) = self.boxes.iter().position(|field| field.id == id) else {
            return;
        };
        self.pastes_are_past(cx);
        let key = self.boxes[at].key.clone();
        if self.cursor.as_ref() == Some(&key) {
            self.cursor = None;
        }
        if self.boxes[at].secret {
            self.boxes[at].has_text = false;
            self.boxes[at].put("", window, cx);
            self.replaced = None;
        }
        self.judge(&key);
        // "1129" is a month too, and stands there as on the card from now on.
        if self.has_month()
            && key == EntryField::Expires.into()
            && !self.is_wrong(&key)
            && let Some(month) = self.session.valid_until().map(month_text)
            && *self.boxes[at].typed(cx) != *month
        {
            self.session.set_text(EntryField::Expires, &month);
        }
        // The name of an own field stands before its value, so nobody is told
        // about it before they were there.
        if let Key::OwnValue(number) = key {
            self.judge(&Key::OwnName(number));
        }
    }

    // --------------------------------------------------------- the cursor --

    /// Puts the cursor into a field: at the end of a name, and into a secret
    /// that shows so that it can be changed.
    pub(super) fn go_to(&mut self, key: &Key, window: &mut Window, cx: &mut Context<MainView>) {
        let shows = self.shows(key);
        let text = self.text(key);
        let Some(field) = self.at_mut(key) else {
            return;
        };
        if field.secret && shows && !text.is_empty() && !field.has_text(cx) {
            if !fits_one_line(&text) {
                window.focus(&field.text, cx);
                return;
            }
            field.put(&text, window, cx);
            field.has_text = true;
        }
        match &field.body {
            Body::Line(state) => state.update(cx, |state, cx| {
                let end = state.value().len();
                state.set_selected_range(end..end, cx);
                state.focus(window, cx);
            }),
            Body::Area(state) => state.update(cx, |state, cx| state.focus(window, cx)),
            Body::Pick(focus) => window.focus(focus, cx),
        }
    }

    /// A long text that nobody is in shows how it begins. The input would
    /// leave it where the cursor was.
    fn show_from_the_start(&self, id: usize, cx: &mut Context<MainView>) {
        let field = self.boxes.iter().find(|field| field.id == id);
        if let Some(state) = field.and_then(|field| field.line()) {
            state.update(cx, |state, cx| state.set_selected_range(0..0, cx));
        }
    }

    /// Puts the cursor back to where it was last, or into the name.
    pub(super) fn go_to_the_last(&mut self, window: &mut Window, cx: &mut Context<MainView>) {
        let last = self.last.clone().filter(|key| self.has(key));
        self.go_to(&last.unwrap_or_else(Self::name), window, cx);
    }

    /// Puts the cursor into `key`, or into the last field if that one is gone.
    pub(super) fn go_to_one_that_is_left(
        &mut self,
        key: Option<Key>,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) {
        let last = self.boxes.last().map(|field| field.key.clone());
        if let Some(key) = key.filter(|key| self.has(key)).or(last) {
            self.go_to(&key, window, cx);
        }
    }

    /// The field after the one with the input `id`, for Return.
    pub(super) fn after(&self, id: usize) -> Option<Key> {
        let at = self.boxes.iter().position(|field| field.id == id)?;
        let mut rest = self.boxes[at + 1..].iter();
        let next = rest.find(|field| !matches!(field.body, Body::Pick(_)))?;
        Some(next.key.clone())
    }

    /// Scrolls so far that the field somebody went to can be seen, and in one
    /// of many lines the caret. Runs once the page is laid out and says
    /// whether it moved.
    pub(super) fn bring_into_view(&self, cx: &App) -> bool {
        let Some(id) = self.bring.take() else {
            return false;
        };
        let Some(field) = self.boxes.iter().find(|field| field.id == id) else {
            return false;
        };
        let caret = match &field.body {
            Body::Area(state) => state.read(cx).cursor_layout().map(|(caret, _)| caret),
            _ => None,
        };
        let Some(seen) = caret.or_else(|| field.seen.get()) else {
            return false;
        };
        let page = self.scroll.bounds();
        let over = page.top() + px(CLEAR) - seen.top();
        let under = seen.bottom() + px(CLEAR) - page.bottom();
        let mut offset = self.scroll.offset();
        let before = offset.y;
        if over > px(0.) {
            offset.y = (offset.y + over).min(px(0.));
        } else if under > px(0.) {
            offset.y = (offset.y - under).max(-self.scroll.max_offset().y);
        }
        self.scroll.set_offset(offset);
        offset.y != before
    }

    // ----------------------------------------------------------- the eye --

    /// Opens the eye of a secret, or closes it. The cursor stays where it is.
    fn toggle_eye(&mut self, key: &Key, window: &mut Window, cx: &mut Context<MainView>) {
        self.shown = (!self.has_an_open_eye(key)).then(|| key.clone());
        self.made_in_the_list = false;
        let is_in = self.cursor.as_ref() == Some(key);
        let has_text = self.at(key).is_some_and(|field| field.has_text(cx));
        if is_in && self.shown.is_some() && !has_text {
            // The input under the dots has to have what shows.
            self.go_to(key, window, cx);
        }
    }

    /// Puts dots over what is typed into a secret, unless its eye is open. Over
    /// a key for one-time codes that is typed for the first time they are only
    /// behind another window.
    fn mask(&self, window: &mut Window, cx: &mut Context<MainView>) {
        for field in &self.boxes {
            let Some(state) = field.line() else {
                continue;
            };
            let masked = if field.secret {
                !self.shows(&field.key)
            } else {
                self.covered && self.is_secret(&field.key)
            };
            if state.read(cx).presentation().is_masked() != masked {
                state.update(cx, |state, cx| state.set_masked(masked, window, cx));
            }
        }
    }

    /// Nothing secret shows any more. What somebody is typing stays, under
    /// dots.
    fn hide(&mut self) {
        self.shown = None;
        self.other_shown = None;
        self.made_in_the_list = false;
        self._hides = None;
    }
}

/// Puts `now` into an input that has `text`, and the cursor behind what stayed
/// of the letters before it.
fn put_beside_the_cursor(
    state: &Entity<InputState>,
    text: &str,
    now: &str,
    window: &mut Window,
    cx: &mut Context<MainView>,
) {
    state.update(cx, |state, cx| {
        let before = text.get(..state.cursor()).unwrap_or(text);
        let at = before.chars().fold(0, |at, typed| {
            let stayed = now[at..].chars().next();
            let stayed = stayed.filter(|stayed| stayed.eq_ignore_ascii_case(&typed));
            at + stayed.map_or(0, char::len_utf8)
        });
        state.set_value(now.to_string(), window, cx);
        state.set_selected_range(at..at, cx);
    });
}

impl MainView {
    fn box_told(
        &mut self,
        id: usize,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        match event {
            InputEvent::Change => editor.take_from(id, window, cx),
            InputEvent::Focus => {
                let field = editor.boxes.iter().find(|field| field.id == id);
                editor.cursor = field.map(|field| field.key.clone());
                editor.last = editor.cursor.clone();
                editor.bring.set(Some(id));
            }
            InputEvent::Blur => {
                editor.leave(id, window, cx);
                // Another app in front takes the focus for a while only.
                if window.is_window_active() {
                    editor.show_from_the_start(id, cx);
                }
                self.lay_out_form(window, cx);
            }
            // One that is held down goes on by one field and no further.
            InputEvent::PressEnter { .. } if key_repeat::is_a_repeat() => return,
            InputEvent::PressEnter { .. } => {
                let field = editor.boxes.iter().find(|field| field.id == id);
                let is_line = field.is_some_and(|field| field.line().is_some());
                if is_line && let Some(next) = editor.after(id) {
                    editor.go_to(&next, window, cx);
                }
            }
        }
        // The gray name follows what is typed elsewhere.
        if let Some(editor) = &mut self.editor
            && let Some(narrow) = editor.narrow
        {
            editor.say_in_gray(narrow, window, cx);
        }
        self.draw_page(cx);
    }

    /// The word of a field with choices has no cursor, nor has a secret of
    /// several lines that shows. Both are scrolled to all the same.
    fn gets_the_focus(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(field) = editor.boxes.iter().find(|field| field.id == id)
        {
            editor.last = Some(field.key.clone());
            editor.bring.set(Some(id));
            self.draw_page(cx);
        }
    }

    fn caret_is_at(&mut self, id: usize, caret: usize) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let field = editor.boxes.iter_mut().find(|field| field.id == id);
        if let Some(field) = field
            && std::mem::replace(&mut field.caret, caret) != caret
            && editor.cursor.as_ref() == Some(&field.key)
        {
            editor.bring.set(Some(id));
        }
    }

    /// The page is about to be drawn in this shape. An empty field says less in
    /// a narrow one, and the dots are over a secret before anybody sees it.
    pub(super) fn editor_is_drawn(
        &mut self,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.look_at_the_cover(window);
        let Some(editor) = &mut self.editor else {
            return;
        };
        if editor.narrow != Some(narrow) {
            editor.say_in_gray(narrow, window, cx);
        }
        editor.mask(window, cx);
        if !editor.passed(window, cx).is_empty() {
            cx.defer_in(window, Self::leave_what_was_passed);
        }
        let (asked, now) = (
            editor.asked(self.state.read(cx)),
            cx.background_executor().now(),
        );
        editor.bar_shown.shows(Some(asked), QUESTION_RESTS, now);
    }

    /// The page is drawn, and what somebody went through before that is left as
    /// if they had been seen there.
    fn leave_what_was_passed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        for id in editor.passed(window, cx) {
            editor.leave(id, window, cx);
        }
        self.lay_out_form(window, cx);
    }

    /// Notes whether something is in front of the form.
    pub(super) fn look_at_the_cover(&mut self, window: &Window) {
        let covered = self.covered || !window.is_window_active();
        if let Some(editor) = &mut self.editor {
            editor.covered = covered;
        }
    }

    /// Whether the keyboard is in something that a space is typed into.
    pub(super) fn types_here(&self, window: &Window, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|editor| {
            let search = editor.folder_search.read(cx).focus_handle(cx);
            let boxes = editor.boxes.iter();
            search.is_focused(window)
                || boxes
                    .filter(|field| !matches!(field.body, Body::Pick(_)))
                    .any(|field| field.focus_handle(cx).is_focused(window))
        })
    }

    pub(super) fn toggle_eye(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.toggle_eye(key, window, cx);
        }
        self.hide_after_a_while(window, cx);
        self.draw_page(cx);
    }

    /// Somebody goes into a secret that shows, to change it.
    pub(super) fn edit_what_shows(
        &mut self,
        key: &Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_field(key, window, cx);
        self.draw_page(cx);
    }

    /// Somebody deleted a secret they do not see. All of it is gone.
    pub(super) fn clear_secret(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.replaces(key);
        editor.write(key, "");
        editor.is_changed_by_hand();
        editor.pastes_are_past(cx);
        editor.rolled_last = false;
        if *key == EntryField::Password.into() {
            editor.before_roll = None;
        }
        self.draw_page(cx);
    }

    /// A secret that shows is hidden again after the time it has in the
    /// reading view, unless somebody is changing it.
    pub(super) fn hide_after_a_while(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let shows = editor.shown.is_some() || editor.made_in_the_list;
        if !shows && editor.other_shown.is_none() {
            editor._hides = None;
            return;
        }
        let time = crate::ui::vm::main::SHOWN_BY_BUTTON;
        editor._hides = Some(cx.spawn_in(window, async move |main, cx| {
            cx.background_executor().timer(time).await;
            let _ = main.update_in(cx, |main, window, cx| {
                let Some(editor) = &mut main.editor else {
                    return;
                };
                if editor.shown.is_some() && editor.shown == editor.cursor {
                    let other = editor.other_shown.take();
                    main.hide_after_a_while(window, cx);
                    if other.is_some() {
                        main.draw_page(cx);
                        last_picture::renew(cx);
                    }
                    return;
                }
                main.hide_in_the_editor(cx);
                last_picture::renew(cx);
            });
        }));
    }

    pub(crate) fn hide_in_the_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.hide();
        }
        self.draw_page(cx);
    }

    /// ⌘Z in a secret that somebody has begun to replace. The input takes
    /// back what was typed, and with the last of it the secret is there again
    /// as it was.
    pub(super) fn undone_in_a_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some((key, _)) = &editor.replaced else {
            return;
        };
        let key = key.clone();
        let Some(field) = editor.at(&key) else {
            return;
        };
        // The input says what became of it after this.
        editor.take_from(field.id, window, cx);
        let is_empty = editor
            .at(&key)
            .is_some_and(|field| field.typed(cx).is_empty());
        if !is_empty {
            return;
        }
        let Some((_, was)) = editor.replaced.take() else {
            return;
        };
        // Another value may have come into the empty field: from a sync, or
        // with the arrow. Nobody takes that back here.
        if !editor.text(&key).is_empty() {
            return;
        }
        editor.write(&key, &was);
        if let Some(field) = editor.at_mut(&key) {
            field.has_text = false;
            // The input forgets what was tried before this.
            field.put("", window, cx);
        }
        // With the eye open it stands in the input, where the cursor is.
        if editor.cursor.as_ref() == Some(&key) {
            editor.go_to(&key, window, cx);
        }
        self.draw_page(cx);
    }
}
