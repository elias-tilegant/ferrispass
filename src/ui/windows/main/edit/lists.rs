//! The lists that hang in the form: the kinds, the places, the rule for new
//! passwords and what a field offers. One is open at a time.
//!
//! A list that opens takes the focus, and one that closes gives it back to
//! what opened it, or to the field its value went into.

use std::time::Instant;

use gpui::{App, Context, SharedString, Window};
use gpui_component::input::InputEvent;

use super::{Editor, Key, MainView, Shown};
use crate::app::AppState;
use crate::app::editor::{
    Addition, EditKind, FolderList, FormField, REMOTE_APPS, ServerProgram, Slot,
};
use crate::app::kinds::{EntryKind, KEY_LINE, KEY_REMOTE_CLIENT, KEY_ROLE, SapRole, classify};
use crate::app::services::settings::SettingsStore;
use crate::domain::{ByName, VaultGroup};
use crate::keepass::password_rule::{PasswordRule, RuleKind};
use crate::keepass::{EntryField, EntryFile};
use crate::tr;
use crate::ui::ds::components::main_window::{
    KindPick, KindsOpen, PlacePick, RuleKind as RuleRow, RulePick,
};
use crate::ui::vm::panel::PanelError;
use crate::ui::vm::question::QUESTION_RESTS;

/// What `SAP_ROLE` can be, in the order a change goes through the systems.
pub(super) const ROLES: [(&str, SapRole); 4] = [
    ("SBX", SapRole::Sbx),
    ("DEV", SapRole::Dev),
    ("QAS", SapRole::Qas),
    ("PRD", SapRole::Prd),
];

/// The list that is open, with the row its mark is on.
#[derive(Clone, PartialEq)]
pub(super) enum Open {
    Kinds(KindsOpen),
    Places {
        at: usize,
        /// The folder the mark was on last, where a new one goes.
        inside: Option<String>,
    },
    /// The same list, while the name of a new folder is typed.
    NewFolder {
        inside: Option<String>,
    },
    Rule(usize),
    /// The choices of a field, or what can be done with an own one.
    Picks(Key, usize),
}

/// What can be done with an own field, in the order of its menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OwnVerb {
    Rename,
    Hide,
    Remove,
}

impl OwnVerb {
    pub const ALL: [OwnVerb; 3] = [Self::Rename, Self::Hide, Self::Remove];
}

pub(super) fn rule_row(kind: RuleKind) -> RuleRow {
    match kind {
        RuleKind::SapGui => RuleRow::SapGui,
        RuleKind::Mixed => RuleRow::Mixed,
        RuleKind::EasyToType => RuleRow::EasyToType,
        RuleKind::Words => RuleRow::Words,
        RuleKind::Digits => RuleRow::Digits,
    }
}

fn rule_kind(row: RuleRow) -> RuleKind {
    match row {
        RuleRow::SapGui => RuleKind::SapGui,
        RuleRow::Mixed => RuleKind::Mixed,
        RuleRow::EasyToType => RuleKind::EasyToType,
        RuleRow::Words => RuleKind::Words,
        RuleRow::Digits => RuleKind::Digits,
    }
}

impl Editor {
    /// Looks through the vault for what the lists offer: the lines its SAP
    /// systems are in, and whether somebody works with systems here.
    pub(super) fn learn(&mut self, state: &AppState) {
        fn entries(group: &VaultGroup, see: &mut impl FnMut(&crate::domain::VaultEntry)) {
            group.entries.iter().for_each(&mut *see);
            for group in &group.groups {
                entries(group, see);
            }
        }
        let Some(vault) = state.open_vault() else {
            return;
        };
        let (mut lines, mut works) = (Vec::new(), false);
        entries(&vault.snapshot().root, &mut |entry| {
            works |= match classify(entry, None) {
                EntryKind::Sap(_) | EntryKind::Server(_) => true,
                // "VPN" in a title is what many have at home.
                EntryKind::Remote(remote) => !remote.source.is_recognised(),
                EntryKind::Wifi(_) | EntryKind::Card(_) | EntryKind::Web(_) => false,
            };
            let mut extras = entry.custom_fields.iter();
            let line = extras.find(|extra| extra.key == KEY_LINE);
            lines.extend(line.map(|line| SharedString::from(line.value.trim().to_string())));
        });
        lines.retain(|line| !line.is_empty());
        lines.sort_by_cached_key(|line| (ByName::of(line), line.clone()));
        lines.dedup();
        self.system_lines = lines;
        self.works = works;
    }

    /// The kinds in the order somebody has use for them, and how many of them
    /// stand as words.
    pub(super) fn kinds(&self) -> (&'static [EditKind], usize) {
        use EditKind::{Card, Login, Note, Remote, Sap, Server, Wifi};
        if self.works {
            (&[Login, Sap, Remote, Server, Note, Wifi, Card], 4)
        } else {
            (&[Login, Note, Wifi, Card, Server, Remote, Sap], 4)
        }
    }

    /// The choices of a field that has some, and the one it has.
    pub(super) fn choices(&self, field: &FormField) -> Option<(Vec<SharedString>, Option<usize>)> {
        let text = self.session.text(field.clone());
        let all: Vec<SharedString> = match field {
            FormField::ConnectWith => ServerProgram::ALL
                .iter()
                .map(|program| program.name().into())
                .collect(),
            FormField::Entry(EntryField::Extra(name)) => match name.as_str() {
                KEY_ROLE => ROLES.iter().map(|(name, _)| (*name).into()).collect(),
                KEY_REMOTE_CLIENT => REMOTE_APPS.iter().map(|app| (*app).into()).collect(),
                KEY_LINE => self.system_lines.clone(),
                _ => return None,
            },
            _ => return None,
        };
        let chosen = all
            .iter()
            .position(|choice| choice.eq_ignore_ascii_case(text.trim()));
        (!all.is_empty()).then_some((all, chosen))
    }

    /// Whether a field has a line on the page.
    pub(super) fn is_shown(&self, field: &FormField) -> bool {
        let mut slots = self.lines.iter().flatten();
        slots.any(|shown| shown.slot.field == *field)
    }

    pub(super) fn find(&self, key: &Key) -> Option<&Shown> {
        self.lines.iter().flatten().find(|shown| match key {
            Key::Field(field) => shown.number.is_none() && shown.slot.field == *field,
            Key::OwnName(number) | Key::OwnValue(number) => shown.number == Some(*number),
        })
    }

    /// The field somebody types in for a change of the form.
    pub(super) fn key_of(&self, field: &FormField) -> Option<Key> {
        // The name stands over the lines.
        if *field == EntryField::Title.into() {
            return Some(Self::name());
        }
        let shown = self
            .lines
            .iter()
            .flatten()
            .find(|shown| shown.slot.field == *field)?;
        Some(match shown.number {
            Some(number) => Key::OwnValue(number),
            None => Key::Field(field.clone()),
        })
    }

    /// Throws the die. Several throws in a row are one step for ⌘Z.
    fn roll(&mut self) {
        if !self.rolled_last || self.before_roll.is_none() {
            self.before_roll = Some(self.session.text(EntryField::Password));
        }
        self.session.roll_password(self.rule);
        self.rolled_last = true;
        self.replaced = None;
    }
}

/// Whether what moved at `at` is too fresh for a press to mean it.
fn rests(at: Option<Instant>, cx: &App) -> bool {
    let now = cx.background_executor().now();
    at.is_some_and(|at| now < at + QUESTION_RESTS)
}

impl MainView {
    fn open_list(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let focus = match &open {
            Open::Kinds(_) => &editor.focus.kind_list,
            Open::Places { .. } | Open::NewFolder { .. } => &editor.focus.place_list,
            Open::Rule(_) => &editor.focus.rule_list,
            Open::Picks(..) => &editor.focus.pick_list,
        };
        window.focus(focus, cx);
        editor.open = Some(open);
        editor.made_in_the_list = false;
        // Who looks for another folder does not leave either.
        editor.stays();
        self.draw_page(cx);
    }

    /// Closes the list that is open. `back` says whether the focus goes to
    /// what opened it: after a press somewhere else it goes there.
    pub(in crate::ui::windows::main) fn close_list(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some(open) = editor.open.take() else {
            return;
        };
        editor.made_in_the_list = false;
        editor.key_is_spent = window.last_input_was_keyboard();
        if matches!(open, Open::Places { .. } | Open::NewFolder { .. }) {
            // Nothing of a search is there when the list opens again.
            editor
                .folder_search
                .update(cx, |search, cx| search.set_value("", window, cx));
        }
        if back {
            match open {
                Open::Kinds(_) => window.focus(&editor.focus.kinds, cx),
                Open::Places { .. } | Open::NewFolder { .. } => {
                    window.focus(&editor.focus.place, cx);
                }
                Open::Rule(_) => window.focus(&editor.focus.rule, cx),
                // The menu of an own field is no part of its value.
                Open::Picks(key @ Key::OwnValue(_), _) => {
                    if let Some(field) = editor.at(&key) {
                        window.focus(&field.ends.list, cx);
                    }
                }
                Open::Picks(key, _) => editor.go_to(&key, window, cx),
            }
        }
        self.draw_page(cx);
    }

    pub(in crate::ui::windows::main) fn list_is_open(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.open.is_some())
    }

    // ------------------------------------------------------------- kinds --

    pub(super) fn open_kinds(
        &mut self,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match at {
            Some(at) => self.open_list(Open::Kinds(KindsOpen { at, all: false }), window, cx),
            None => self.close_list(true, window, cx),
        }
    }

    pub(super) fn move_in_kinds(&mut self, to: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(Open::Kinds(open)) = &mut editor.open
        {
            open.at = to;
            self.draw_page(cx);
        }
    }

    pub(super) fn pick_kind(
        &mut self,
        pick: KindPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = match pick {
            KindPick::Kind(at) => {
                let editor = self.editor.as_ref();
                editor.and_then(|editor| editor.kinds().0.get(at).copied())
            }
            KindPick::More => {
                if let Some(editor) = &mut self.editor
                    && let Some(Open::Kinds(open)) = &mut editor.open
                {
                    open.all = true;
                }
                self.draw_page(cx);
                return;
            }
            // Not offered yet.
            KindPick::FromMessage => None,
        };
        let Some(kind) = kind else {
            return;
        };
        let rule = self.rule_for(kind, cx);
        if let Some(editor) = self.form_at_hand(window, cx) {
            editor.session.set_kind(kind);
            editor.rule = rule;
        }
        self.close_list(true, window, cx);
        self.form_changed(window, cx);
    }

    // ------------------------------------------------------------ places --

    /// The folders this entry can go to, as the list has them now.
    pub(super) fn folders(&self, cx: &App) -> Option<FolderList> {
        let editor = self.editor.as_ref()?;
        let query = editor.folder_search.read(cx).value();
        let state = self.state.read(cx);
        state.folders_for_editor(&editor.session, &query)
    }

    /// The ids of the rows: the vault itself while nothing is searched for,
    /// and the folders.
    pub(super) fn places(&self, cx: &App) -> Vec<String> {
        let Some(folders) = self.folders(cx) else {
            return Vec::new();
        };
        let editor = self.editor.as_ref();
        let searches = editor.is_some_and(|editor| {
            let query = editor.folder_search.read(cx).value();
            !query.trim().is_empty()
        });
        let top = (!searches).then_some(folders.top);
        let folders = folders.folders.into_iter().map(|folder| folder.id);
        top.into_iter().chain(folders).collect()
    }

    /// The list has the folders the vault has by now. When a sync put another
    /// one over the mark, that stays where it was, and a press that was on its
    /// way is none.
    pub(super) fn places_follow(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        let (places, here) = (self.places(cx), self.current_place(cx));
        let Some(editor) = &mut self.editor else {
            return;
        };
        let before = std::mem::replace(&mut editor.places, places);
        let Some(Open::Places { at, .. }) = &mut editor.open else {
            return;
        };
        if by_hand {
            editor.places_moved = None;
        } else if before != editor.places {
            editor.places_moved = Some(cx.background_executor().now());
            let marked = before.get(*at);
            let marked = marked.and_then(|id| editor.places.iter().position(|it| it == id));
            *at = marked.unwrap_or(here);
        }
    }

    pub(super) fn open_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folders) = self.folders(cx) else {
            return;
        };
        let at = self.current_place(cx);
        self.say_in_the_search(tr!("main.edit.search_folders"), window, cx);
        self.open_list(Open::Places { at, inside: None }, window, cx);
        self.places_follow(true, cx);
        if folders.is_tree {
            self.focus_the_search(window, cx);
        }
    }

    /// The row of the folder the entry is in.
    fn current_place(&self, cx: &App) -> usize {
        let places = self.places(cx);
        let editor = self.editor.as_ref();
        editor
            .and_then(|editor| {
                let folder = editor.session.folder();
                places.iter().position(|place| place == folder)
            })
            .unwrap_or(0)
    }

    fn say_in_the_search(&self, words: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.folder_search.update(cx, |search, cx| {
                search.set_value("", window, cx);
                search.set_placeholder(words, window, cx);
            });
        }
    }

    fn focus_the_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor
                .folder_search
                .update(cx, |search, cx| search.focus(window, cx));
        }
    }

    pub(super) fn move_in_places(
        &mut self,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.places(cx).get(to).cloned();
        if let Some(editor) = &mut self.editor
            && let Some(Open::Places { at, inside }) = &mut editor.open
        {
            *at = to;
            // The pointer goes over other folders on its way to the last row.
            if window.last_input_was_keyboard()
                && let Some(place) = place
            {
                *inside = Some(place);
            }
            self.draw_page(cx);
        }
    }

    pub(super) fn folder_was_typed(
        &mut self,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let searches = !self.typed_folder(cx).is_empty();
        let first = if searches { 0 } else { self.current_place(cx) };
        if let Some(editor) = &mut self.editor
            && let Some(Open::Places { at, .. }) = &mut editor.open
        {
            *at = first;
        }
        self.places_follow(true, cx);
        self.draw_page(cx);
    }

    fn typed_folder(&self, cx: &App) -> String {
        let editor = self.editor.as_ref();
        editor
            .map(|editor| editor.folder_search.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }

    pub(super) fn pick_place(
        &mut self,
        pick: PlacePick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            PlacePick::Place(at) => {
                let Some(editor) = self.form_at_hand(window, cx) else {
                    return;
                };
                if rests(editor.places_moved, cx) {
                    return;
                }
                let Some(folder) = editor.places.get(at) else {
                    return;
                };
                editor.session.set_folder(folder);
                self.close_list(true, window, cx);
                self.form_changed(window, cx);
            }
            PlacePick::NewFolder => self.new_folder(window, cx),
        }
    }

    /// The folder a new one goes into: the one the keys were on last, or the
    /// one the entry is in.
    pub(in crate::ui::windows::main) fn new_folder_goes_into(&self) -> Option<String> {
        let editor = self.editor.as_ref()?;
        let (Open::Places { inside, .. } | Open::NewFolder { inside }) = editor.open.as_ref()?
        else {
            return None;
        };
        let inside = inside.clone();
        Some(inside.unwrap_or_else(|| editor.session.folder().to_string()))
    }

    /// Makes the folder whose name was typed. Without a name it asks for one,
    /// in the same place.
    pub(in crate::ui::windows::main) fn new_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(inside) = self.new_folder_goes_into() else {
            return;
        };
        let name = self.typed_folder(cx);
        if name.is_empty() {
            let editor = self.editor.as_mut();
            if let Some(editor) = editor
                && matches!(editor.open, Some(Open::Places { .. }))
            {
                editor.open = Some(Open::NewFolder {
                    inside: Some(inside),
                });
                self.say_in_the_search(tr!("main.folder.name"), window, cx);
                self.focus_the_search(window, cx);
                self.draw_page(cx);
            }
            return;
        }
        self.form_at_hand(window, cx);
        let made = match &mut self.editor {
            Some(editor) => self.state.update(cx, |state, cx| {
                state.create_folder_for_editor(&mut editor.session, &inside, &name, cx)
            }),
            None => return,
        };
        self.close_list(true, window, cx);
        self.form_changed(window, cx);
        if let Err(error) = made
            && let Some(editor) = &mut self.editor
        {
            editor.refused = Some(editor.why_not(&error));
        }
    }

    // ------------------------------------------------- the die, the rule --

    /// Makes a new password. It stays hidden if the old one was.
    pub(super) fn roll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.form_at_hand(window, cx) {
            editor.roll();
            window.focus(&editor.focus.die, cx);
        }
        self.form_changed(window, cx);
    }

    pub(super) fn open_rule(
        &mut self,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match at {
            Some(at) => self.open_list(Open::Rule(at), window, cx),
            None => self.close_list(true, window, cx),
        }
    }

    pub(super) fn move_in_rule(&mut self, to: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(Open::Rule(at)) = &mut editor.open
        {
            *at = to;
            self.draw_page(cx);
        }
    }

    /// Changes the rule, which is remembered for entries of this kind, and
    /// makes a password by it.
    pub(super) fn pick_rule(
        &mut self,
        pick: RulePick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        let rule = match pick {
            RulePick::Kind(row) => {
                let kind = rule_kind(row);
                // The same row again throws again and keeps the length.
                if kind == editor.rule.kind() {
                    editor.rule
                } else {
                    PasswordRule::new(kind)
                }
            }
            RulePick::Length(length) => editor.rule.with_length(length),
            RulePick::Symbols(on) => editor.rule.with_symbols(on),
            RulePick::NoLookAlikes(on) => editor.rule.without_look_alikes(on),
        };
        editor.rule = rule;
        editor.roll();
        editor.made_in_the_list = matches!(editor.open, Some(Open::Rule(_)));
        let kind = editor.session.kind();
        SettingsStore::handle(cx).update(cx, |store, cx| {
            store.update(|settings| settings.password_rules.remember(kind, rule), cx);
        });
        self.hide_after_a_while(window, cx);
        self.form_changed(window, cx);
    }

    /// ⌘Z after a throw of the die: the password from before. Anything else
    /// that was typed is the input's own to take back.
    pub(super) fn undo_roll(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return false;
        };
        if !editor.rolled_last {
            return false;
        }
        let Some(before) = editor.before_roll.take() else {
            return false;
        };
        editor.rolled_last = false;
        editor.session.set_text(EntryField::Password, &before);
        self.form_changed(window, cx);
        true
    }

    // ------------------------------------------------ choices of a field --

    pub(super) fn open_picks(
        &mut self,
        key: &Key,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match at {
            Some(at) => self.open_list(Open::Picks(key.clone(), at), window, cx),
            None => self.close_list(true, window, cx),
        }
    }

    pub(super) fn move_in_picks(&mut self, to: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(Open::Picks(_, at)) = &mut editor.open
        {
            *at = to;
            self.draw_page(cx);
        }
    }

    pub(super) fn pick_choice(
        &mut self,
        field: &FormField,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.form_at_hand(window, cx)
            && let Some((choices, _)) = editor.choices(field)
            && let Some(choice) = choices.get(at)
        {
            editor.session.set_text(field.clone(), choice);
        }
        self.form_changed(window, cx);
        self.close_list(true, window, cx);
    }

    /// Runs a row of the menu of an own field.
    pub(super) fn run_own(
        &mut self,
        number: usize,
        verb: OwnVerb,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = Key::OwnValue(number);
        match verb {
            OwnVerb::Rename => {
                self.close_list(false, window, cx);
                self.go_to_field(&Key::OwnName(number), window, cx);
            }
            OwnVerb::Hide => {
                if let Some(editor) = self.form_at_hand(window, cx)
                    && let Some(row) = editor.row(number)
                    && let Some(extra) = editor.session.fields().custom_fields.get(row)
                {
                    let mut extra = extra.clone();
                    extra.protected = !extra.protected;
                    editor.session.set_extra(row, extra);
                    // Whoever hides a value wants to see the dots.
                    editor.shown = editor.shown.take().filter(|shown| *shown != key);
                }
                self.form_changed(window, cx);
                self.close_list(true, window, cx);
            }
            OwnVerb::Remove => {
                self.close_list(false, window, cx);
                self.remove_field(&key, window, cx);
            }
        }
    }

    // ------------------------------------------- fields that come and go --

    /// Shows a field that was not there, with the cursor in it. A file has to
    /// be chosen first.
    pub(super) fn add_field(
        &mut self,
        addition: Addition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if addition == Addition::File {
            self.choose_files(window, cx);
            return;
        }
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        editor.session.add(addition);
        self.form_changed(window, cx);
        let Some(editor) = &self.editor else {
            return;
        };
        let key = match addition {
            Addition::OneTimeCode => EntryField::OneTimeCode.into(),
            Addition::ValidUntil => EntryField::Expires.into(),
            Addition::Tags => Key::Field(FormField::Tags),
            Addition::OwnField | Addition::File => {
                let last = editor.own.iter().max_by_key(|own| own.row);
                let Some(last) = last else {
                    return;
                };
                Key::OwnName(last.number)
            }
        };
        self.go_to_field(&key, window, cx);
    }

    /// Takes a field away with its value. The cursor goes on to the one after
    /// it.
    pub(super) fn remove_field(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        let next = editor.at(key).and_then(|field| editor.after(field.id));
        if rests(editor.lines_moved, cx) {
            return;
        }
        let Some(shown) = editor.find(key) else {
            return;
        };
        let (mut slot, number) = (shown.slot.clone(), shown.number);
        // Somebody may have emptied a row over it since the page was laid out.
        slot.own = number.and_then(|number| editor.row(number));
        if number.is_some() && slot.own.is_none() {
            return;
        }
        editor.session.remove(&slot);
        // Another own field may have the same name, so the numbers of those
        // below it move up here, where it is known which one went.
        if let (Some(number), Some(gone)) = (number, slot.own) {
            editor.own.retain(|own| own.number != number);
            for own in editor.own.iter_mut().filter(|own| own.row > gone) {
                own.row -= 1;
            }
        }
        editor.shown = editor.shown.take().filter(|shown| shown != key);
        if *key == EntryField::Expires.into() {
            editor.odd_date = None;
        }
        self.form_changed(window, cx);
        self.a_line_went(next, window, cx);
    }

    /// Whether the key that is down has closed a list and is still held.
    pub(super) fn key_is_spent(&mut self, is_held: bool) -> bool {
        self.editor.as_mut().is_some_and(|editor| {
            editor.key_is_spent &= is_held;
            editor.key_is_spent
        })
    }

    /// Whether the lines have moved so lately that a press from `began` was
    /// for what stood there before.
    pub(super) fn lines_moved_since(&self, began: Instant) -> bool {
        let moved = self.editor.as_ref().and_then(|editor| editor.lines_moved);
        moved.is_some_and(|moved| began < moved + QUESTION_RESTS)
    }

    /// The lines under one that went stand higher now, so the second half of a
    /// double click would be on the next one. The cursor goes to `key`.
    fn a_line_went(&mut self, key: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.lines_moved = Some(cx.background_executor().now());
            editor.go_to_one_that_is_left(key, window, cx);
        }
    }

    /// Goes to the day the entry expired, to type another one over it.
    pub(super) fn ask_for_a_new_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_over_the_text_in(&EntryField::Expires.into(), window, cx);
    }

    /// Opens the address in the form, where the new password has to be changed
    /// before it is saved here. Everything in the form stays as it is.
    pub(super) fn open_website_in_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draw_page(cx);
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        let address = editor.session.website().map(str::to_string);
        let entry = editor.entry.clone();
        if !self.opens_website(address.as_deref(), entry.as_ref(), cx) {
            self.say(PanelError::WebsiteFailed.text(), cx);
        }
    }

    /// Takes the day away that is over. The die has the keyboard then, since
    /// the button is gone.
    pub(super) fn expire_no_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        editor.session.set_valid_until(None);
        window.focus(&editor.focus.die, cx);
        self.form_changed(window, cx);
    }

    /// Takes a file out of the entry.
    pub(super) fn remove_file(&mut self, slot: &Slot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        if rests(editor.lines_moved, cx) {
            return;
        }
        editor.session.remove(slot);
        self.form_changed(window, cx);
        self.a_line_went(None, window, cx);
    }

    /// Takes one change back. The cursor goes to the field it was in.
    pub(super) fn take_change_back(
        &mut self,
        field: &FormField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        if rests(editor.lines_moved, cx) {
            return;
        }
        // An own field that gets its old name back goes by that one then.
        let was = match editor.key_of(field) {
            Some(Key::OwnValue(number)) => Some(Key::OwnName(number)),
            _ => None,
        };
        let is_gone = editor.key_of(field).is_none();
        editor.session.take_back(field);
        match field {
            FormField::Entry(EntryField::Expires) => editor.odd_date = None,
            FormField::Entry(EntryField::Password) => {
                editor.before_roll = None;
                editor.rolled_last = false;
            }
            _ => {}
        }
        let kind = editor.session.kind();
        let rule = self.rule_for(kind, cx);
        if let Some(editor) = &mut self.editor
            && *field == FormField::Kind
        {
            editor.rule = rule;
        }
        self.form_changed(window, cx);
        let Some(editor) = &mut self.editor else {
            return;
        };
        match field {
            FormField::Kind => window.focus(&editor.focus.kinds, cx),
            FormField::Entry(EntryField::Folder) => window.focus(&editor.focus.place, cx),
            field => {
                let key = editor.key_of(field).or(was);
                if is_gone {
                    self.a_line_went(key, window, cx);
                } else {
                    editor.go_to_one_that_is_left(key, window, cx);
                }
            }
        }
    }

    /// Asks for files and adds them. They are read beside the window, and what
    /// was chosen for one editor never gets into another.
    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(number) = self.editor.as_ref().map(|editor| editor.number) else {
            return;
        };
        let chosen = (self.host.choose_files)(window, cx);
        cx.spawn_in(window, async move |main, cx| {
            for path in chosen.await {
                let read = cx
                    .background_executor()
                    .spawn(async move { EntryFile::read(&path) })
                    .await;
                let _ = main.update_in(cx, |main, window, cx| {
                    let Some(editor) = &mut main.editor else {
                        return;
                    };
                    if editor.number != number {
                        return;
                    }
                    let trouble = match read {
                        Ok(file) => {
                            // They stand by name, so others can be under it
                            // now.
                            editor.session.add_file(file);
                            editor.lines_moved = Some(cx.background_executor().now());
                            None
                        }
                        Err(trouble) => Some(trouble.text().into()),
                    };
                    // It was chosen a while ago, so this answers nothing that
                    // is asked by now.
                    editor.touched |= trouble.is_none();
                    editor.refused = trouble;
                    main.lay_out_form(window, cx);
                });
            }
        })
        .detach();
    }
}
