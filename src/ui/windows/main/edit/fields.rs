//! The fields of the form, line by line, with what stands under them.

use gpui::{
    AnyElement, App, ClickEvent, Entity, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use gpui_component::input::InputState;
use zeroize::Zeroizing;

use super::boxes::{Body, FieldBox};
use super::draw::{Form, does, moves, with};
use super::lists::{Open, OwnVerb, ROLES, rule_row};
use super::{Answer, Key, MainView, Shown, dates};
use crate::app::editor::{
    AfterRoll, EditKind, FormField, Remark, Slot, month_text, rolled_text, rule_kinds, size_text,
    typed_text,
};
use crate::app::kinds::{
    KEY_CVV, KEY_LINE, KEY_NUMBER, KEY_PIN, KEY_ROLE, KEY_SID, KEY_SSID, SapRole, is_secret,
};
use crate::i18n::{current_language, fmt::written_date};
use crate::keepass::password_rule::RuleKind;
use crate::keepass::{EntryField, FieldQuestion};
use crate::launch::sap::{KEY_CLIENT, KEY_HOST, KEY_INSTANCE};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    EditField, EditLine, EditNote, EntryStep, OtherVersion, PasswordField, Picks, QuietVerb,
    RuleList, SelectField, Tool,
};
use crate::ui::ds::components::{OneLine, fits_one_line};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::secret_input::{Secret, SecretInput};
use crate::ui::shown::{line, line_of_a_secret};
use crate::ui::vm::main::{field_name, file_name, role_word};
use crate::ui::vm::readable::readable;
use crate::{tp, tr};

/// The width of the name of an own field, in points.
const OWN_NAME: f32 = 144.;

/// The dots of a hidden value in a small field, as many as a PIN has. Longer
/// ones look the same.
const FEW_DOTS: usize = 4;

/// How a field differs from the file.
enum Mark {
    Same,
    /// The file has no such field.
    New,
    /// The arrow puts it back.
    Back(FormField),
}

/// The parts that can say so.
trait Marks: Sized {
    fn with_a_word(self) -> Self;
    fn with_arrow(self, back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;

    fn marked(self, mark: Mark, form: &Form) -> Self {
        match mark {
            Mark::Same => self,
            Mark::New => self.with_a_word(),
            Mark::Back(field) => self.with_arrow(form.takes_back(field)),
        }
    }
}

macro_rules! marks {
    ($($part:ty),*) => {$(
        impl Marks for $part {
            fn with_a_word(self) -> Self {
                self.changed(true)
            }

            fn with_arrow(
                self,
                back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
            ) -> Self {
                self.on_undo(back)
            }
        }
    )*};
}

marks!(EditField, PasswordField, SelectField);

/// How a value is set, and the room it takes beside others. A value the kind
/// has no field for has a line to itself, and buttons that need the room.
fn look(slot: &Slot, kind: EditKind) -> (bool, Option<f32>) {
    let (identifier, width) = look_of(&slot.field, kind);
    let is_left_over =
        slot.removable && matches!(slot.field, FormField::Entry(EntryField::Extra(_)));
    (identifier, width.filter(|_| !is_left_over))
}

fn look_of(field: &FormField, kind: EditKind) -> (bool, Option<f32>) {
    match field {
        FormField::Address | FormField::Entry(EntryField::Url | EntryField::OneTimeCode) => {
            (true, None)
        }
        FormField::ConnectWith => (false, Some(120.)),
        FormField::Port => (true, Some(82.)),
        FormField::Entry(EntryField::Expires) if kind == EditKind::Card => (true, Some(94.)),
        FormField::Entry(EntryField::Expires) => (false, Some(EditField::DATE)),
        FormField::Entry(EntryField::Extra(name)) => match name.as_str() {
            KEY_SID | KEY_CLIENT => (true, Some(76.)),
            KEY_INSTANCE => (true, Some(82.)),
            KEY_ROLE => (false, Some(150.)),
            KEY_HOST | KEY_SSID | KEY_NUMBER => (true, None),
            KEY_CVV => (true, Some(114.)),
            KEY_PIN => (true, Some(140.)),
            KEY_LINE => (false, None),
            _ if kind == EditKind::Remote => (false, Some(170.)),
            _ => (false, None),
        },
        _ => (false, None),
    }
}

/// Builds the input of a secret. Copy and Cut do nothing in it, also while it
/// shows: a copy goes through the button that clears the clipboard later.
fn secret_input(
    state: &Entity<InputState>,
    key: &Key,
) -> impl FnOnce(SharedString) -> SecretInput + use<> {
    let input = SecretInput::new(state, true, None);
    let input = if *key == EntryField::OneTimeCode.into() {
        input.key_for_codes()
    } else {
        input
    };
    |name| input.name(name).in_password_field()
}

impl Form<'_> {
    pub fn line(&self, line: &[Shown]) -> AnyElement {
        let Some(first) = line.first() else {
            return div().into_any_element();
        };
        let label = match first.number {
            Some(_) => tr!("editor.label.own_field"),
            None => first.slot.label.clone().into(),
        };
        let mut row = EditLine::new(self.shape, label);
        let mut keys = Vec::new();
        for (at, shown) in line.iter().enumerate() {
            let label = shown.slot.label.clone();
            row = match (at, line.len()) {
                (0, _) => row,
                (1, 3..) => row.label(label),
                (_, 3..) => row.label_apart_from(EntryStep::NoCopiedDots, label),
                _ => row.label_apart_from(EntryStep::Narrow, label),
            };
            match shown.number {
                Some(number) => {
                    keys.extend([Key::OwnName(number), Key::OwnValue(number)]);
                    row = self.own(row, shown, number);
                }
                None => {
                    keys.push(Key::Field(shown.slot.field.clone()));
                    row = self.of_the_kind(row, shown);
                }
            }
            if let Some(question) = self.question(&shown.slot.field) {
                let other = self.other_version(question);
                row = row.under(if question.removed_here {
                    other.last()
                } else {
                    other
                });
            }
            if let Some(note) = self.pasted(shown) {
                row = row.under(note);
            }
            if let Some(note) = self.says_under(shown) {
                row = row.under(note);
            }
            if shown.slot.field == EntryField::Password.into()
                && let Some(note) = self.still_expired()
            {
                row = row.under(note);
            }
        }
        self.placed(row, &keys)
    }

    // --------------------------------------------------- what is changed --

    fn was_there(&self, field: &FormField) -> bool {
        let in_file = self.editor.session.fields_in_file();
        match field {
            FormField::Tags => !in_file.tags.is_empty(),
            FormField::File(name) => in_file.files.iter().any(|file| file.name() == name),
            FormField::Entry(EntryField::Extra(name)) => {
                let mut extras = in_file.custom_fields.iter();
                extras.any(|extra| extra.key.trim() == name)
            }
            FormField::Entry(field) => {
                let value = in_file.value(field);
                value.is_some_and(|value| !value.text.is_empty())
            }
            _ => true,
        }
    }

    fn mark(&self, shown: &Shown) -> Mark {
        let field = &shown.slot.field;
        if !self.is_changed(field) {
            Mark::Same
        } else if shown.slot.removable && !self.was_there(field) {
            Mark::New
        } else {
            Mark::Back(field.clone())
        }
    }

    /// The marks of an own field: at its name, and at its value.
    fn own_marks(&self, shown: &Shown, value: &str) -> (Mark, Mark) {
        let session = &self.editor.session;
        let field = &shown.slot.field;
        if session.is_new() {
            return (Mark::Same, Mark::Same);
        }
        if self.was_there(field) {
            return (Mark::Same, self.mark(shown));
        }
        // One that only got another name counts as one change, and its old
        // name is none.
        let extras = &session.fields().custom_fields;
        let was = session.fields_in_file().custom_fields.iter().any(|was| {
            let old = FormField::from(EntryField::Extra(was.key.clone()));
            let is_gone = !extras.iter().any(|extra| extra.key == was.key);
            is_gone && was.value == value && !self.changes.contains(&old)
        });
        if was && self.is_changed(field) {
            (Mark::Back(field.clone()), Mark::Same)
        } else {
            (Mark::New, Mark::New)
        }
    }

    // -------------------------------------------------------- the fields --

    fn of_the_kind(&self, row: EditLine, shown: &Shown) -> EditLine {
        let field = &shown.slot.field;
        let name = SharedString::from(shown.slot.label.clone());
        if let FormField::File(file) = field {
            return row.field(self.file(shown, name, file));
        }
        let key = Key::Field(field.clone());
        let Some(place) = self.editor.at(&key) else {
            return row;
        };
        let mark = self.mark(shown);
        let (identifier, width) = look(&shown.slot, self.editor.session.kind());
        let removes = shown
            .slot
            .removable
            .then(|| self.removes(place, &key, &name));
        let wrong = self.editor.judged.contains(&key);
        match &place.body {
            Body::Pick(focus) => {
                let role = SapRole::parse(&self.editor.session.text(field.clone()));
                let is_role = *field == FormField::from(EntryField::Extra(KEY_ROLE.into()));
                let value = if is_role {
                    self.role().map(role_word).unwrap_or_default()
                } else {
                    SharedString::from(line(&self.editor.session.text(field.clone())))
                };
                let mut pick = SelectField::new(("edit", place.id), name, value)
                    .production(is_role && role.or(self.role()) == Some(SapRole::Prd))
                    .focus_handle(focus.clone())
                    .marked(mark, self);
                if let Some(width) = width {
                    pick = pick.width(width);
                }
                if let Some(picks) = self.picks(&key, field, place) {
                    pick = pick.picks(picks);
                }
                row.field(pick)
            }
            Body::Area(state) => {
                let mut area = EditField::area(("edit", place.id), name, state).marked(mark, self);
                if self.editor.session.kind() == EditKind::Note {
                    area = area.alone();
                }
                row.field(tools(area, removes))
            }
            Body::Line(state) if place.secret => {
                let mut secret = self.secret(&key, place, state, name.clone());
                secret = secret.wrong(wrong);
                if let Some(tool) = self.copies(place, &key, &name) {
                    secret = secret.tool(tool);
                }
                if let Some(tool) = removes {
                    secret = secret.tool(tool);
                }
                if *field == EntryField::Password.into() {
                    secret = self.with_die(secret);
                }
                if let FormField::Entry(EntryField::Extra(name)) = field
                    && is_secret(name)
                {
                    secret = secret.number();
                }
                if let Some(width) = width {
                    secret = secret.width(width).dots(FEW_DOTS);
                }
                let secret = secret.marked(mark, self);
                row.field(secret.undo_focus(place.ends.undo.clone()))
            }
            Body::Line(state) => {
                let mut text = EditField::new(("edit", place.id), name, state)
                    .wrong(wrong)
                    .marked(mark, self)
                    .undo_focus(place.ends.undo.clone());
                if identifier {
                    text = text.identifier();
                }
                if self.editor.is_secret(&key) {
                    text = text.uncopied();
                }
                if let FormField::Entry(field) = field {
                    text = match field {
                        EntryField::OneTimeCode => text.holds(OneLine::CodeKey),
                        EntryField::Url => text.holds(OneLine::Link),
                        _ => text,
                    };
                }
                if let Some(width) = width {
                    text = text.width(width);
                }
                if let Some(picks) = self.picks(&key, field, place) {
                    text = text.picks(picks);
                }
                let row = row.field(tools(text, removes));
                match self.days_left(field) {
                    Some(words) => row.after(words),
                    None => row,
                }
            }
        }
    }

    fn days_left(&self, field: &FormField) -> Option<SharedString> {
        let is_date = *field == EntryField::Expires.into() && !self.editor.has_month();
        if !is_date || self.editor.odd_date.is_some() {
            return None;
        }
        let day = self.editor.session.valid_until()?;
        let days = dates::days_until(day, chrono::Local::now().date_naive())?;
        Some(tp!("main.edit.in_days", days))
    }

    /// The button that copies what is in a secret field now, hidden or not. After
    /// that it has a check until the clipboard or the field has something else.
    fn copies(&self, place: &FieldBox, key: &Key, name: &str) -> Option<Tool> {
        if !self.editor.copies(key) {
            return None;
        }
        let is_done = self.main.has_copied(self.editor, key);
        let icon = if is_done { FpIcon::Check } else { FpIcon::Copy };
        let copied = key.clone();
        let tool = Tool::new(
            ("edit-copy", place.id),
            icon,
            tr!("main.field.copy", field = name),
        )
        .done(is_done)
        .focus_handle(place.ends.copy.clone())
        .on_click(self.click(move |main, window, cx| main.copy_in_form(&copied, window, cx)));
        Some(if *key == self.editor.meant_by_keys() {
            tool.keys("cmd-shift-c")
        } else {
            tool
        })
    }

    /// The button at the end of a field that takes it away.
    fn removes(&self, place: &FieldBox, key: &Key, name: &str) -> Tool {
        let key = key.clone();
        Tool::new(
            ("edit-remove", place.id),
            FpIcon::Close,
            tr!("main.edit.remove", field = name),
        )
        .focus_handle(place.ends.remove.clone())
        .on_click(self.click_in_a_line(move |main, window, cx| {
            main.remove_field(&key, window, cx);
        }))
    }

    fn file(&self, shown: &Shown, name: SharedString, file: &str) -> EditField {
        let files = self.editor.session.files();
        let at = files.iter().position(|known| known.name() == file);
        let size = at.map(|at| size_text(files[at].size()));
        let called = file_name(file);
        let id = at.unwrap_or_default();
        let size = div()
            .flex_none()
            .text_style(TextStyle::Callout)
            .text_color(self.cx.ds().colors.text_secondary.hsla)
            .children(size);
        let what = div()
            .flex()
            .min_w(gpui::px(0.))
            .items_center()
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Body)
            .child(div().min_w(gpui::px(0.)).truncate().child(called.clone()))
            .child(size);
        let slot = shown.slot.clone();
        let removes = Tool::new(
            ("edit-remove-file", id),
            FpIcon::Close,
            tr!("main.edit.remove", field = called),
        )
        .on_click(self.click_in_a_line(move |main, window, cx| {
            main.remove_file(&slot, window, cx);
        }));
        EditField::framing(("edit-file", id), name, what, None)
            .marked(self.mark(shown), self)
            .tool(removes)
    }

    fn picks(&self, key: &Key, field: &FormField, place: &FieldBox) -> Option<Picks> {
        let (choices, chosen) = self.editor.choices(field)?;
        let words = choices.into_iter().enumerate().map(|(at, words)| {
            let is_role = *field == FormField::from(EntryField::Extra(KEY_ROLE.into()));
            let role = ROLES.get(at).filter(|_| is_role);
            role.map_or(words, |(_, role)| role_word(*role))
        });
        let picked = field.clone();
        Some(
            self.hangs(Picks::new(words, chosen), key, place)
                .on_pick(with(self.this, move |main, at, window, cx| {
                    main.pick_choice(&picked, at, window, cx);
                })),
        )
    }

    /// The list or the menu of a field, with what opens and closes it.
    fn hangs(&self, picks: Picks, key: &Key, place: &FieldBox) -> Picks {
        let editor = self.editor;
        let at = match &editor.open {
            Some(Open::Picks(open, at)) if open == key => Some(*at),
            _ => None,
        };
        let opens = key.clone();
        let picks = picks
            .open(at)
            .hangs_in(&editor.room)
            .on_open(with(self.this, move |main, at, window, cx| {
                main.open_picks(&opens, at, window, cx);
            }))
            .on_move(moves(self.this, |main, to, _, cx| {
                main.move_in_picks(to, cx);
            }));
        // A field that is typed in keeps its own focus, and the chevron has
        // another.
        let opener = match &place.body {
            Body::Pick(_) => place.focus_handle(self.cx),
            _ => place.ends.list.clone(),
        };
        picks.focus(opener, editor.focus.pick_list.clone())
    }

    /// A field with a name somebody gave it.
    fn own(&self, row: EditLine, shown: &Shown, number: usize) -> EditLine {
        let editor = self.editor;
        let (name_key, key) = (Key::OwnName(number), Key::OwnValue(number));
        let (Some(name_box), Some(place)) = (editor.at(&name_key), editor.at(&key)) else {
            return row;
        };
        // VoiceOver calls the value what the person called it.
        let label = field_name(&shown.slot.label);
        let (at_name, at_value) = self.own_marks(shown, &editor.text(&key));
        let Some(state) = name_box.line() else {
            return row;
        };
        let name = tr!("main.edit.field_name_empty");
        let name = EditField::new(("edit", name_box.id), name, state)
            .wrong(editor.judged.contains(&name_key))
            .width(OWN_NAME)
            .marked(at_name, self);
        let row = row.field(name);
        let hides = editor.is_secret(&key);
        let rows = OwnVerb::ALL.map(|verb| match verb {
            OwnVerb::Rename => (FpIcon::Tag, tr!("main.edit.own.rename")),
            OwnVerb::Hide if hides => (FpIcon::Eye, tr!("main.edit.own.always_show")),
            OwnVerb::Hide => (FpIcon::EyeOff, tr!("main.edit.own.hide")),
            OwnVerb::Remove => (FpIcon::Close, tr!("main.edit.own.remove")),
        });
        let menu = Picks::menu(tr!("main.edit.field_menu"), rows);
        let menu =
            self.hangs(menu, &key, place)
                .on_pick(with(self.this, move |main, at, window, cx| {
                    if let Some(verb) = OwnVerb::ALL.get(at) {
                        main.run_own(number, *verb, window, cx);
                    }
                }));
        let removes = self.removes(place, &key, &label);
        let copies = self.copies(place, &key, &label);
        let row = match &place.body {
            Body::Line(state) if place.secret => {
                let mut secret = self.secret(&key, place, state, label).menu(menu);
                if let Some(tool) = copies {
                    secret = secret.tool(tool);
                }
                let secret = secret.tool(removes).marked(at_value, self);
                row.field(secret.undo_focus(place.ends.undo.clone()))
            }
            Body::Line(state) => row.field(
                EditField::new(("edit", place.id), label, state)
                    .picks(menu)
                    .tool(removes)
                    .marked(at_value, self)
                    .undo_focus(place.ends.undo.clone()),
            ),
            Body::Area(state) => row.field(
                EditField::area(("edit", place.id), label, state)
                    .holds(if hides {
                        OneLine::Secret
                    } else {
                        OneLine::Words
                    })
                    .picks(menu)
                    .tool(removes)
                    .marked(at_value, self)
                    .undo_focus(place.ends.undo.clone()),
            ),
            Body::Pick(_) => row,
        };
        row.below_when_narrow()
    }

    // ----------------------------------------------------------- secrets --

    /// A field with dots, the text while its eye is open, or the input while
    /// somebody types.
    fn secret(
        &self,
        key: &Key,
        place: &FieldBox,
        state: &Entity<InputState>,
        name: SharedString,
    ) -> PasswordField {
        let editor = self.editor;
        let field = PasswordField::new(("edit", place.id), name, self.shape)
            .hangs_in(&editor.room)
            .assistive(self.main.assistive);
        let field = if editor.has_no_eye(key) {
            field
        } else {
            let eye = key.clone();
            field
                .eye_focus(place.ends.eye.clone())
                .on_eye(self.click(move |main, window, cx| main.toggle_eye(&eye, window, cx)))
        };
        let shows = editor.shows(key);
        if place.has_text(self.cx) {
            return field.typed(state, shows, secret_input(state, key));
        }
        let secret = editor.text(key);
        if secret.is_empty() {
            return field.empty(state, secret_input(state, key));
        }
        let is_password = *key == EntryField::Password.into();
        if !shows {
            let clears = key.clone();
            let field = field.waits(state, secret_input(state, key));
            return field.on_clear(does(self.this, move |main, _, cx| {
                main.clear_secret(&clears, cx);
            }));
        }
        let of_words = is_password
            && (editor.session.rolled()).is_some_and(|rule| rule.kind() == RuleKind::Words);
        let one_line = fits_one_line(&secret);
        let field = field.revealed(secret, of_words);
        if !one_line {
            return field.focus_handle(place.text.clone());
        }
        if is_password && matches!(editor.open, Some(Open::Rule(_))) {
            return field;
        }
        let edits = key.clone();
        field.on_edit(does(self.this, move |main, window, cx| {
            main.edit_what_shows(&edits, window, cx);
        }))
    }

    /// The password also has the die and the rule for it.
    fn with_die(&self, field: PasswordField) -> PasswordField {
        let editor = self.editor;
        let focus = &editor.focus;
        let sap_gui = rule_kinds(editor.session.kind()).contains(&RuleKind::SapGui);
        let kind = editor.rule.kind();
        let list = match editor.open {
            Some(Open::Rule(at)) => {
                let lengths = kind.lengths();
                let mut list = RuleList::new(rule_row(kind), editor.rule.length(), at)
                    .sap_gui(sap_gui)
                    .between(*lengths.start(), *lengths.end());
                if let Some(on) = editor.rule.symbols() {
                    list = list.symbols(on);
                }
                if let Some(on) = editor.rule.avoids_look_alikes() {
                    list = list.no_look_alikes(on);
                }
                Some(match editor.session.rolled() {
                    Some(rule) => list.says(rolled_text(rule, &editor.session.fields().password)),
                    None => list,
                })
            }
            _ => None,
        };
        field
            .still(self.is_production())
            .rule(list)
            .roll_focus(focus.die.clone())
            .rule_focus(focus.rule.clone(), focus.rule_list.clone())
            .on_roll(self.click(MainView::roll))
            .on_rule(with(self.this, MainView::pick_rule))
            .on_open(
                RuleList::start(rule_row(kind), sap_gui),
                with(self.this, MainView::open_rule),
            )
            .on_move(moves(self.this, |main, to, _, cx| {
                main.move_in_rule(to, cx);
            }))
    }

    // ------------------------------------------- what stands under them --

    /// A secret that did not take what was pasted.
    fn pasted(&self, shown: &Shown) -> Option<EditNote> {
        let field = &shown.slot.field;
        let key = match shown.number {
            Some(number) => Key::OwnValue(number),
            None => Key::Field(field.clone()),
        };
        let secret = match key {
            Key::OwnValue(_) => Secret::Own,
            _ if *field == EntryField::Password.into() => Secret::Password,
            _ => Secret::Other,
        };
        let place = self.editor.at(&key)?;
        let words = SecretInput::turned_away(place.line()?, secret, self.cx)?;
        Some(EditNote::new(("edit-pasted", place.id), words))
    }

    fn says_under(&self, shown: &Shown) -> Option<EditNote> {
        let editor = self.editor;
        let session = &editor.session;
        let field = &shown.slot.field;
        let key = match shown.number {
            Some(number) => Key::OwnValue(number),
            None => Key::Field(field.clone()),
        };
        let id = ("edit-says", editor.at(&key).map_or(0, |place| place.id));
        if let Some(question) = self.question(field) {
            return (!question.removed_here).then(|| EditNote::new(id, self.yours(question)));
        }
        if let Some(number) = shown.number {
            let nameless = editor.judged.contains(&Key::OwnName(number));
            return nameless.then(|| EditNote::wrong(id, tr!("main.edit.no_field_name")));
        }
        let FormField::Entry(field) = field else {
            return None;
        };
        if editor.judged.contains(&key) {
            if *field == EntryField::Expires && !editor.has_month() {
                let example = super::draw::an_example_of_a_day();
                return Some(EditNote::wrong(
                    id,
                    tr!("main.edit.odd_date", example = example),
                ));
            }
            let wrong = session.wrong(field)?;
            return Some(EditNote::wrong(id, wrong.text()));
        }
        // What is good about a key is said once somebody is done with it.
        let is_in = editor.cursor.as_ref() == Some(&key);
        if *field == EntryField::Password {
            return self.about_the_password(id);
        }
        if *field == EntryField::OneTimeCode
            && !self.was_there(&shown.slot.field)
            && (is_in || session.text(field.clone()).is_empty())
        {
            return Some(EditNote::new(id, tr!("main.edit.key_where")));
        }
        let remark = session.remark(field).filter(|_| !is_in)?;
        Some(match remark {
            Remark::KeyRecognized => EditNote::new(id, remark.text()),
            Remark::LaunchFile | Remark::LaunchValue | Remark::NetworkPassword => {
                EditNote::hint(id, remark.text())
            }
        })
    }

    pub fn yours(&self, question: &FieldQuestion) -> SharedString {
        if question.field != EntryField::Password {
            return tr!("main.edit.yours_applies_field");
        }
        let words = tr!("main.edit.yours_applies");
        if self.keeps_versions {
            return words;
        }
        // The other one would be gone.
        let first = words.lines().next().unwrap_or_default();
        first.to_string().into()
    }

    /// How good the password is, and what a new one means elsewhere.
    fn about_the_password(&self, id: (&'static str, usize)) -> Option<EditNote> {
        let session = &self.editor.session;
        if let Some(remark) = session.remark(&EntryField::Password) {
            return Some(EditNote::hint(id, remark.text()));
        }
        let Some(rule) = session.rolled() else {
            let password = FormField::from(EntryField::Password);
            if !session.is_changed(&password) {
                return None;
            }
            let words = typed_text(session.kind(), session.fields())?;
            return Some(EditNote::new(id, words));
        };
        let made_of = rolled_text(rule, &session.fields().password);
        let away = matches!(self.editor.open, Some(Open::Rule(_)));
        let note = match session.after_roll(self.keeps_versions) {
            Some(AfterRoll::Lost(words)) => EditNote::hint(id, words).offers(self.website()),
            Some(AfterRoll::Kept {
                where_it_stays,
                short,
                next,
            }) => {
                let old = if self.shape.narrow() {
                    short
                } else {
                    where_it_stays
                };
                EditNote::new(id, format!("{made_of} {old}"))
                    .then(next)
                    .offers(self.website())
            }
            Some(AfterRoll::New(question)) => EditNote::new(id, made_of)
                .then(question)
                .offers(self.website()),
            None => EditNote::new(id, made_of),
        };
        Some(note.away(away))
    }

    /// The way to where the new password has to be changed before it is saved
    /// here, if the address in the form opens as a website.
    fn website(&self) -> Option<QuietVerb> {
        self.editor.session.website()?;
        let open = QuietVerb::new("edit-website", tr!("main.action.open_website"));
        let open = open
            .leads_out()
            .on_click(self.click(MainView::open_website_in_form));
        Some(open)
    }

    /// The entry has a new password and goes on counting as expired, which
    /// nobody would think of. Which day is next is for them to say.
    fn still_expired(&self) -> Option<EditNote> {
        let editor = self.editor;
        if matches!(editor.open, Some(Open::Rule(_))) || editor.odd_date.is_some() {
            return None;
        }
        let words = editor.session.still_expired()?;
        let new_date = QuietVerb::new("edit-new-date", words.new_date)
            .on_click(self.click(MainView::ask_for_a_new_date));
        let no_expiry = QuietVerb::new("edit-no-expiry", words.no_expiry)
            .on_click(self.click(MainView::expire_no_more));
        Some(EditNote::hint("edit-expired", words.text).offers([new_date, no_expiry]))
    }

    /// The value from elsewhere, with what takes it over.
    pub fn other_version(&self, question: &FieldQuestion) -> OtherVersion {
        let editor = self.editor;
        let field = question.field.clone();
        let at = editor.questions.iter().position(|asked| asked == question);
        let id = at.unwrap_or_default();
        let words = if question.theirs.is_none() && matches!(field, EntryField::Extra(_)) {
            tr!("editor.changed.remove_field")
        } else {
            tr!("editor.changed.take_other")
        };
        let take = QuietVerb::new(("edit-take", id), words)
            .on_click(self.answers(Answer::TakeOther(field.clone())));
        let label = editor.label(&FormField::from(&field));
        let text = question.theirs.as_ref().map(|theirs| match field {
            EntryField::Folder => {
                let name = self.main.folder_name_of(&theirs.text, self.cx);
                Zeroizing::new(name.to_string())
            }
            EntryField::Expires => {
                let day = theirs.time().map(|time| {
                    let there = chrono::TimeZone::from_utc_datetime(&chrono::Local, &time);
                    match there.date_naive() {
                        day if editor.has_month() => month_text(day),
                        day => written_date(day, current_language()),
                    }
                });
                Zeroizing::new(day.unwrap_or_default())
            }
            // As the page shows them.
            EntryField::Title | EntryField::Username => {
                Zeroizing::new(readable(&theirs.text).unwrap_or_default().to_string())
            }
            _ => theirs.text.clone(),
        });
        // The entry can have grown without end elsewhere.
        let text = text.filter(|text| !text.is_empty()).map(line_of_a_secret);
        let there = match &text {
            Some(_) => tr!("editor.changed.there"),
            None => tr!("editor.changed.there_empty"),
        };
        let other = OtherVersion::new(("edit-other", id), self.shape, there, label, take)
            .assistive(self.main.assistive);
        let other = match &field {
            EntryField::Extra(name) if is_secret(name) => other.number(),
            _ => other,
        };
        let Some(text) = text else {
            return other.open("");
        };
        if !question.secret {
            // The number of a card shows, though not behind another window.
            let is_secret = matches!(&field, EntryField::Extra(name) if is_secret(name));
            return if is_secret && editor.covered {
                other
            } else {
                other.open(text.to_string())
            };
        }
        let other = if editor.other_shown.as_ref() == Some(&field) && !editor.covered {
            other.revealed(text, false)
        } else {
            other
        };
        // An eye answers nothing, so a quick second click closes it again.
        other.on_eye(self.click(move |main, window, cx| {
            main.toggle_the_other(&field, window, cx);
        }))
    }
}

fn tools(field: EditField, removes: Option<Tool>) -> EditField {
    match removes {
        Some(tool) => field.tool(tool),
        None => field,
    }
}
