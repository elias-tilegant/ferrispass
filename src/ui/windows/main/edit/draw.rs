//! How the form looks: the bar, the head, the sentence over the fields and
//! what stands around them. The fields themselves are in `fields.rs`.
//!
//! The parts are those of the design system, and the composition is the one
//! of the drawings, which are in the gallery.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, InteractiveElement as _,
    IntoElement as _, KeyDownEvent, ParentElement as _, Pixels, SharedString, Styled as _,
    WeakEntity, Window, canvas, div, prelude::FluentBuilder as _,
};
use gpui_component::input::Enter;
use zeroize::Zeroizing;

use super::lists::Open;
use super::{Answer, Editor, Key, MainView};
use crate::app::AppState;
use crate::app::actions::{MAIN_QUESTION_CONTEXT, MainDiscard};
use crate::app::editor::{EditKind, FormField};
use crate::app::kinds::{KEY_ROLE, KEY_SID, SapRole, Sid};
use crate::domain::FaviconImage;
use crate::i18n::{current_language, fmt::written_date};
use crate::keepass::{Deleted, EntryField, FieldQuestion};
use crate::platform::key_repeat;
use crate::ui::ds::components::main_window::{
    AddLine, EditBar, EditField, EditLine, EditNote, EditSays, EditTitle, EntryColumn, EntryShape,
    EntryTile, Fact, Facts, KindChoice, KindWords, PlaceChoice, PlaceList, PlaceWord, QuietVerb,
    RemovedField, SaveButton, SaysRoom, TileLetter,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::main::{DetailVm, ListKind, Page, Unsaved, field_name, file_name, folder_name};
use crate::ui::vm::question_text;
use crate::ui::vm::readable::{cleaned, entry_title};
use crate::ui::windows::main::list::tile;
use crate::ui::windows::main::on;
use crate::{tp, tr};

/// What a part of the form is drawn with.
pub(super) struct Form<'a> {
    pub main: &'a MainView,
    pub this: &'a WeakEntity<MainView>,
    pub editor: &'a Editor,
    pub shape: EntryShape,
    pub changes: Vec<FormField>,
    pub keeps_versions: bool,
    pub cx: &'a App,
}

/// A handler of a part that moves the mark in a list to a row, also while the
/// key for it is held.
pub(super) fn moves(
    this: &WeakEntity<MainView>,
    run: impl Fn(&mut MainView, usize, &mut Window, &mut Context<MainView>) + 'static,
) -> impl Fn(usize, &mut Window, &mut App) + 'static {
    let this = this.clone();
    move |to, window, cx| {
        let _ = this.update(cx, |main, cx| run(main, to, window, cx));
    }
}

/// A handler of a part that hands out a value. This and [`does`] are the way in
/// for every key that a part takes itself, and one that is held does nothing
/// here: it went down for what was there before.
pub(super) fn with<T: 'static>(
    this: &WeakEntity<MainView>,
    run: impl Fn(&mut MainView, T, &mut Window, &mut Context<MainView>) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let this = this.clone();
    move |value, window, cx| {
        if !key_repeat::is_a_repeat() {
            let _ = this.update(cx, |main, cx| run(main, value, window, cx));
        }
    }
}

/// A handler of a part that hands out nothing. See [`with`].
pub(super) fn does(
    this: &WeakEntity<MainView>,
    run: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let run = with(this, move |main, (), window, cx| run(main, window, cx));
    move |window, cx| run((), window, cx)
}

impl MainView {
    /// The page while an entry is edited.
    pub(in crate::ui::windows::main) fn form(
        &mut self,
        this: &WeakEntity<MainView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.editor_is_drawn(self.shape(window, cx).narrow(), window, cx);
        let editor = self.editor.as_ref()?;
        let form = Form {
            main: self,
            this,
            editor,
            shape: self.shape(window, cx),
            changes: editor.changes(),
            keeps_versions: self.state.read(cx).keeps_earlier_versions(),
            cx,
        };
        Some(form.page())
    }
}

impl Editor {
    /// Whether nothing was in the form at first. A copy has all of another
    /// entry in it, and looks like that one.
    fn began_empty(&self) -> bool {
        self.session.is_new() && !self.session.is_new_copy()
    }

    /// The kind its picture is of: the one the list has for it after a save. A
    /// new entry shows what it is going to be.
    pub(super) fn kind_now(&self) -> ListKind {
        let session = &self.session;
        match session.kind() {
            EditKind::Login if !self.began_empty() => {
                ListKind::by_what_it_has(&session.after_saving())
            }
            EditKind::Login => ListKind::Web,
            EditKind::Note => ListKind::Note,
            EditKind::Wifi => ListKind::Wifi,
            EditKind::Card => ListKind::Card,
            EditKind::Server => ListKind::Server,
            EditKind::Remote => ListKind::Remote,
            EditKind::Sap => ListKind::Sap,
        }
    }

    /// The icon of a website. It is stored with the entry, so another address
    /// does not take it away.
    pub(super) fn icon_now(&self) -> Option<FaviconImage> {
        let icon = self.icon.clone();
        icon.filter(|_| self.kind_now() == ListKind::Web)
    }

    /// The letter of a website, which follows the title.
    pub(super) fn letter_now(&self) -> Option<TileLetter> {
        if self.kind_now() != ListKind::Web || self.began_empty() {
            return None;
        }
        let title = self.session.text(EntryField::Title);
        entry_title(&title).and_then(|name| TileLetter::of(&name))
    }

    /// Looks up the icon in the open vault. An entry that was deleted
    /// meanwhile keeps the one it had.
    pub(super) fn learn_the_icon(&mut self, state: &AppState) {
        let Some((vault, id)) = state.open_vault().zip(self.session.entry_id()) else {
            return;
        };
        if let Some(entry) = vault.snapshot().find_entry(id) {
            self.icon = entry.favicon.image.clone();
        }
    }
}

/// Notes where its line is, for `seen`.
fn notes_place(seen: Vec<Rc<Cell<Option<Bounds<Pixels>>>>>) -> impl gpui::IntoElement {
    canvas(
        move |bounds, _, _| {
            for seen in &seen {
                seen.set(Some(bounds));
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

impl Form<'_> {
    pub fn click(
        &self,
        run: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        on(self.this, move |main, _: &ClickEvent, window, cx| {
            run(main, window, cx);
        })
    }

    /// A button that takes something out of a line or puts it back. The lines
    /// under it move then, so a press that began before that, or the second
    /// half of a double click, is not meant for the one that is there now.
    pub fn click_in_a_line(
        &self,
        run: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        on(self.this, move |main, click: &ClickEvent, window, cx| {
            let began = main.began(click, cx).at;
            if click.click_count() < 2 && !main.lines_moved_since(began) {
                run(main, window, cx);
            }
        })
    }

    /// A verb that answers what the bar or a line under it asks.
    pub fn answers(&self, answer: Answer) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        on(self.this, move |main, click: &ClickEvent, window, cx| {
            main.answer(answer.clone(), Some(click), window, cx);
        })
    }

    pub fn is_changed(&self, field: &FormField) -> bool {
        !self.editor.session.is_new() && self.changes.contains(field)
    }

    /// The page as the entry was read, for its icon and when it was changed.
    fn read(&self) -> Option<&DetailVm> {
        let page = self.main.vm.page().and_then(Page::entry)?;
        (Some(&page.key) == self.main.edited().as_ref()).then_some(page)
    }

    /// `line` in the place of the boxes `keys`.
    pub fn placed(&self, line: impl gpui::IntoElement, keys: &[Key]) -> AnyElement {
        let seen = keys
            .iter()
            .filter_map(|key| Some(self.editor.at(key)?.seen.clone()))
            .collect();
        div()
            .relative()
            .child(line)
            .child(notes_place(seen))
            .into_any_element()
    }

    fn page(&self) -> AnyElement {
        let editor = self.editor;
        let mut column = EntryColumn::new(
            ElementId::from("main-form"),
            tr!("main.region.entry"),
            self.shape,
        )
        .bar(self.bar())
        .scroll(&editor.scroll)
        .lists(&editor.room)
        .child(self.placed(self.title(), &[Editor::name()]))
        .child(self.says());
        column = add_all(column, Some(self.asked_about_the_head()));
        let lines: Vec<AnyElement> = editor.lines.iter().map(|line| self.line(line)).collect();
        // What is gone stands where it stood, before the notes.
        let last = lines.len().saturating_sub(1).max(1);
        let mut gone = Some(self.removed());
        for (at, line) in lines.into_iter().enumerate() {
            if at == last {
                column = add_all(column, gone.take());
            }
            column = column.child(line);
        }
        column = add_all(column, gone.take());
        column = column.child(self.additions());
        if let Some(kept) = self.kept() {
            column = column.child(kept);
        }
        let brings = self.this.clone();
        let brings = canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let moved = brings.read_with(cx, |main, cx| {
                    let editor = main.editor.as_ref();
                    editor.is_some_and(|editor| editor.bring_into_view(cx))
                });
                if moved.unwrap_or_default() {
                    window.request_animation_frame();
                }
            },
        );
        let discard = does(self.this, |main, window, cx| {
            main.answer(Answer::Discard, None, window, cx);
        });
        let (this, returns) = (self.this.clone(), self.this.clone());
        div()
            .id("form")
            .size_full()
            .when(editor.asks.is_some(), |this| {
                this.key_context(MAIN_QUESTION_CONTEXT)
                    .on_action(move |_: &MainDiscard, window, cx| discard(window, cx))
            })
            // A key took a row of a list, and the word that opened it has the
            // keyboard again, or the field the choice went into. The repeats
            // would press that word, or be typed.
            .capture_key_down(move |press: &KeyDownEvent, window, cx| {
                let is_spent = this.update(cx, |main, cx| {
                    let presses = press.keystroke.key == "space" && !main.types_here(window, cx);
                    main.key_is_spent(press.is_held) || press.is_held && presses
                });
                if is_spent.unwrap_or_default() {
                    cx.stop_propagation();
                }
            })
            // Return comes as a command where somebody types.
            .capture_action(move |_: &Enter, _, cx| {
                let is_held = key_repeat::is_a_repeat();
                let is_spent = returns.update(cx, |main, _| main.key_is_spent(is_held));
                if is_spent.unwrap_or_default() {
                    cx.stop_propagation();
                }
            })
            .child(column.child(brings))
            .into_any_element()
    }

    // --------------------------------------------------------------- bar --

    fn save_button(&self, words: SharedString) -> SaveButton {
        let editor = self.editor;
        let button = SaveButton::new("edit-save", words.clone())
            .short(editor.save_words_in_short(words))
            .focus_handle(editor.focus.save.clone())
            .on_click(self.answers(Answer::Save));
        match editor.calm() {
            Some(calm) => button.calm(calm.text()),
            None => button,
        }
    }

    fn bar(&self) -> EditBar {
        let editor = self.editor;
        let shape = self.shape;
        let discard = || {
            QuietVerb::new("edit-discard", tr!("main.edit.discard"))
                .on_click(self.answers(Answer::Discard))
        };
        let copied = editor.discards_the_only_copy();
        if editor.asks.is_some() {
            // There is always one here, and for an entry that was deleted it
            // says what it does.
            let save = editor.save_words().unwrap_or(tr!("main.edit.save"));
            return EditBar::asks(
                "edit-bar",
                shape,
                if editor.asks_about_the_rest {
                    tr!("main.edit.save_rest_first")
                } else {
                    tr!("main.edit.save_first")
                },
                discard().keys("cmd-backspace"),
                QuietVerb::new("edit-keep", tr!("main.edit.keep_editing"))
                    .short(tr!("main.edit.keep_editing_short"))
                    .focus_handle(editor.focus.keep.clone())
                    .on_click(self.answers(Answer::Keep)),
                self.save_button(save),
            )
            .knowing(copied.then(|| tr!("main.edit.copied_unsaved")));
        }
        // It may never get into the file, so this does not tell them to save it.
        let copied = copied && editor.trouble_to_show().is_some();
        let knowing = copied.then(|| tr!("main.edit.copied_not_in_file"));
        let changes = editor.how_many_changes();
        let (count, short) = if editor.session.is_new() && editor.trouble().is_none() {
            let words = tr!("main.tools.new_entry");
            (words.clone(), words)
        } else if changes == 0 {
            Default::default()
        } else {
            (
                tp!("main.edit.changes", changes),
                tp!("main.edit.changes_short", changes),
            )
        };
        if editor.trouble().is_some() {
            let close = QuietVerb::new("edit-close", tr!("main.edit.close"))
                .focus_handle(editor.focus.close.clone())
                .on_click(self.answers(Answer::Close));
            let save = editor.save_words().map(|words| self.save_button(words));
            return EditBar::failed("edit-bar", shape, count, short, discard(), close, save)
                .knowing(knowing);
        }
        // A save that runs is not canceled any more.
        let (cancel, close) = (tr!("main.edit.cancel"), tr!("main.edit.close"));
        let (words, others) = if editor.closes(self.main.state.read(self.cx)) {
            (close, cancel)
        } else {
            (cancel, close)
        };
        let cancel = QuietVerb::new("edit-cancel", words)
            .as_wide_as(others)
            // It stands where "Close" does after a save that failed, which
            // goes away while FerrisPass tries again.
            .focus_handle(editor.focus.close.clone())
            .on_click(self.answers(Answer::Leave));
        let save = editor.save_words().unwrap_or(tr!("main.edit.save"));
        EditBar::new(
            "edit-bar",
            shape,
            count,
            short,
            cancel,
            self.save_button(save),
        )
        .knowing(knowing)
    }

    // -------------------------------------------------------------- head --

    /// The role of an SAP system, as the entry says it or as its id does.
    pub fn role(&self) -> Option<SapRole> {
        if self.editor.session.kind() != EditKind::Sap {
            return None;
        }
        SapRole::parse(self.said(KEY_ROLE).trim())
    }

    /// What stands in an extra field, also in gray.
    fn said(&self, key: &str) -> Zeroizing<String> {
        let session = &self.editor.session;
        let field = FormField::from(EntryField::Extra(key.to_string()));
        match session.proposed(&field) {
            Some(proposed) => Zeroizing::new(proposed),
            None => session.text(field),
        }
    }

    /// Nothing plays near a production system.
    pub fn is_production(&self) -> bool {
        self.role() == Some(SapRole::Prd)
    }

    fn tile(&self) -> EntryTile {
        let kind = self.editor.kind_now();
        let sid = (kind == ListKind::Sap)
            .then(|| Sid::parse(self.said(KEY_SID).trim()))
            .flatten();
        let icon = self.editor.icon_now();
        let letter = self.editor.letter_now();
        tile(kind, sid.as_ref(), icon, letter, self.is_production())
    }

    fn title(&self) -> EditTitle {
        let editor = self.editor;
        let key = Editor::name();
        let field = editor.at(&key);
        let id = field.map_or(0, |field| field.id);
        let state = field.and_then(|field| field.line());
        let mut title = match state {
            Some(state) => {
                let mut name = EditField::new(("edit", id), tr!("main.edit.name"), state);
                if self.is_changed(&EntryField::Title.into()) {
                    name = name.on_undo(self.takes_back(EntryField::Title.into()));
                }
                EditTitle::new(self.shape, self.tile(), name)
            }
            // Every form has its name first.
            None => {
                let nothing = EditField::framing("edit-name", tr!("main.edit.name"), div(), None);
                EditTitle::new(self.shape, self.tile(), nothing)
            }
        };
        title = title.kind(self.kinds());
        title.place(self.place())
    }

    pub fn takes_back(
        &self,
        field: FormField,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.click_in_a_line(move |main, window, cx| main.take_change_back(&field, window, cx))
    }

    fn kinds(&self) -> KindWords {
        let editor = self.editor;
        let (kinds, first) = editor.kinds();
        let chosen = editor.session.kind();
        let chosen = kinds.iter().position(|kind| *kind == chosen).unwrap_or(0);
        let choices = kinds.iter().map(|kind| {
            let icon = match kind {
                EditKind::Login => FpIcon::TypeWeb,
                EditKind::Note => FpIcon::TypeNote,
                EditKind::Wifi => FpIcon::TypeWifi,
                EditKind::Card => FpIcon::TypeCard,
                EditKind::Server => FpIcon::TypeServer,
                EditKind::Remote => FpIcon::TypeRemote,
                EditKind::Sap => FpIcon::TypeSap,
            };
            KindChoice::new(icon, kind.label())
        });
        let open = match editor.open {
            Some(Open::Kinds(open)) => Some(open),
            _ => None,
        };
        let mut words = KindWords::new("edit-kinds", self.shape, choices, first, chosen)
            .open(open)
            .hangs_in(&editor.room)
            .focus_handle(editor.focus.kinds.clone())
            .list_focus(editor.focus.kind_list.clone())
            .on_pick(with(self.this, MainView::pick_kind))
            .on_open(with(self.this, MainView::open_kinds))
            .on_move(moves(self.this, |main, to, _, cx| {
                main.move_in_kinds(to, cx);
            }));
        if !editor.session.is_new() {
            words = words.of_entry();
        }
        if self.is_changed(&FormField::Kind) {
            words = words.on_undo(self.takes_back(FormField::Kind));
        }
        words
    }

    fn place(&self) -> PlaceWord {
        let editor = self.editor;
        let folder = editor.session.folder();
        let name = self.main.folder_name(folder, self.cx);
        let vault = self.main.vault_name();
        let mut word = PlaceWord::new(
            "edit-place",
            self.shape,
            self.main.vault_mark(),
            vault,
            name,
        )
        .open(self.places())
        .hangs_in(&editor.room)
        .focus_handle(editor.focus.place.clone())
        .list_focus(editor.focus.place_list.clone())
        .on_pick(with(self.this, MainView::pick_place))
        .on_open(with(self.this, |main, open, window, cx| {
            if open {
                main.open_places(window, cx);
            } else {
                main.close_list(true, window, cx);
            }
        }))
        .on_move(moves(self.this, MainView::move_in_places));
        let field = FormField::from(EntryField::Folder);
        if self.is_changed(&field) {
            word = word.on_undo(self.takes_back(field));
        }
        word
    }

    fn places(&self) -> Option<PlaceList> {
        let editor = self.editor;
        let (at, names) = match editor.open.as_ref()? {
            Open::Places { at, .. } => (*at, false),
            Open::NewFolder { .. } => (0, true),
            _ => return None,
        };
        let folders = self.main.folders(self.cx)?;
        let query = editor.folder_search.read(self.cx).value();
        let searches = !names && !query.trim().is_empty();
        let current = editor.session.folder();
        let vault = (!searches && !names).then(|| {
            PlaceChoice::vault(self.main.vault_mark(), self.main.vault_name())
                .current(folders.top == current)
        });
        let of_folders = folders.folders.iter().filter(|_| !names).map(|folder| {
            let name = folder_name(&folder.name);
            let choice = if searches {
                let marked = found_in(&name, &query);
                PlaceChoice::found(name, marked, cleaned(&folder.inside))
            } else {
                PlaceChoice::folder(name, folder.depth)
            };
            choice.current(folder.id == current)
        });
        let places: Vec<PlaceChoice> = vault.into_iter().chain(of_folders).collect();
        let mut list = PlaceList::new(places, at);
        if folders.is_tree || names {
            list = list.searches(&editor.folder_search);
        }
        let inside = self.main.new_folder_goes_into();
        match inside.and_then(|inside| self.main.folder_name(&inside, self.cx)) {
            Some(inside) => Some(list.new_folder_in(inside)),
            None => Some(list),
        }
    }

    // --------------------------------------------- the sentence over it --

    fn says(&self) -> EditSays {
        let editor = self.editor;
        let session = &editor.session;
        let room = match session.kind() {
            EditKind::Sap => SaysRoom::Kept,
            _ => SaysRoom::Open,
        };
        let mut says = EditSays::new("edit-says", self.shape, room);
        if let Some(reaches) = &editor.reaches {
            says = says.reaches(reaches.clone());
        }
        let unsaved = self.main.vm.unsaved().map(|unsaved| Unsaved {
            something_is_typed: unsaved.copied && self.main.loses_at_a_lock(self.cx),
            ..unsaved
        });
        if let Some(words) = editor.failure(unsaved) {
            return says.failed(words);
        }
        match editor.deleted {
            Some(Deleted::InTrash(_)) => return says.elsewhere(tr!("editor.deleted.in_trash")),
            Some(Deleted::ForGood) => return says.elsewhere(tr!("editor.deleted.for_good")),
            None => {}
        }
        match editor.questions.as_slice() {
            [] => {}
            [question] => return says.elsewhere(question_text(question)),
            several => {
                return says.elsewhere(tp!("main.edit.changed_elsewhere", several.len()));
            }
        }
        if let Some(words) = editor.replaced() {
            return says.failed(words);
        }
        let parts = session.sign_in_line().unwrap_or_default();
        parts.into_iter().fold(says, |says, part| {
            let Some(field) = part.field else {
                return says.words(part.text);
            };
            let key = Key::from(field.clone());
            let label = editor.label(&field.into());
            says.field(
                part.text,
                label,
                self.click(move |main, window, cx| main.go_to_field(&key, window, cx)),
            )
        })
    }

    pub fn question(&self, field: &FormField) -> Option<&FieldQuestion> {
        let mut questions = self.editor.questions.iter();
        questions.find(|question| {
            let about = FormField::from(&question.field);
            // One address has three fields. The question is under the first.
            let is_address = *field == FormField::Address && question.field == EntryField::Url;
            about == *field || is_address
        })
    }

    // -------------------------------------------------- around the lines --

    /// The questions about what is not among the lines: the name and the
    /// folder. What was changed here stands right over them.
    fn asked_about_the_head(&self) -> Vec<AnyElement> {
        let editor = self.editor;
        let mut lines: Vec<AnyElement> = Vec::new();
        for (at, question) in editor.questions.iter().enumerate() {
            let field = FormField::from(&question.field);
            let is_url = question.field == EntryField::Url && editor.is_shown(&FormField::Address);
            if editor.is_shown(&field) || is_url || question.removed_here {
                continue;
            }
            let line = EditLine::new(self.shape, editor.label(&field))
                .field(self.other_version(question))
                .under(EditNote::new(("edit-asked", at), self.yours(question)));
            lines.push(line.into_any_element());
        }
        lines
    }

    /// The fields that are gone and were there when the entry was saved.
    fn removed(&self) -> Vec<AnyElement> {
        let editor = self.editor;
        let session = &editor.session;
        let has_place = |field: &FormField| {
            let elsewhere = [
                FormField::Kind,
                EntryField::Title.into(),
                EntryField::Folder.into(),
            ];
            elsewhere.contains(field) || editor.is_shown(field)
        };
        let mut gone: Vec<FormField> = Vec::new();
        if !session.is_new() {
            let changes = self.changes.iter();
            gone.extend(changes.filter(|field| !has_place(field)).cloned());
        }
        let files = gone
            .iter()
            .filter(|field| matches!(field, FormField::File(_)))
            .count();
        let kept = session.after_removal(self.keeps_versions);
        let mut files_left = files;
        let mut lines: Vec<AnyElement> = Vec::new();
        for (at, field) in gone.iter().enumerate() {
            let label = editor.label(field);
            let id = ("edit-gone", at);
            let mut note = None;
            let words = match (field, &kept) {
                (FormField::File(_), Some(kept)) if files == 1 => kept.clone().into(),
                (FormField::File(name), _) => {
                    files_left -= 1;
                    note = kept.clone().filter(|_| files_left == 0);
                    tr!("main.edit.removed_one", name = file_name(name))
                }
                _ => tr!("main.edit.removed"),
            };
            let removed =
                RemovedField::new(id, label.clone(), words).on_undo(self.takes_back(field.clone()));
            let mut line = EditLine::new(self.shape, label).field(removed);
            if let Some(note) = note {
                line = line.under(EditNote::new(("edit-gone-says", at), note));
            }
            if let Some(question) = self.question(field) {
                line = line.under(self.other_version(question).last());
            }
            lines.push(line.into_any_element());
        }
        lines
    }

    fn additions(&self) -> AddLine {
        let additions = self.editor.session.additions();
        additions
            .into_iter()
            .fold(AddLine::new("edit-add", self.shape), |line, addition| {
                line.word(
                    addition.label(),
                    self.click(move |main, window, cx| main.add_field(addition, window, cx)),
                )
            })
    }

    /// When the entry was changed last, and that it has earlier versions.
    fn kept(&self) -> Option<Facts> {
        let page = self.read()?;
        let changed = page.changed.as_ref()?;
        let value: SharedString = match &page.earlier_versions {
            Some(versions) => format!("{changed} \u{b7} {versions}").into(),
            None => changed.clone(),
        };
        let fact = Fact::new(tr!("main.facts.changed"), value);
        Some(Facts::new("edit-changed", self.shape, [fact]).edited())
    }
}

fn add_all(column: EntryColumn, lines: Option<Vec<AnyElement>>) -> EntryColumn {
    let lines = lines.into_iter().flatten();
    lines.fold(column, |column, line| column.child(line))
}

impl Editor {
    /// What a field is called, also one that is gone.
    pub(super) fn label(&self, field: &FormField) -> SharedString {
        let known = self.labels.iter().find(|(known, _)| known == field);
        if let Some((_, label)) = known {
            return label.clone();
        }
        match field {
            FormField::Entry(EntryField::Title) => tr!("main.edit.name"),
            FormField::Entry(EntryField::Folder) => tr!("main.edit.place_name"),
            FormField::Entry(EntryField::Extra(name)) => field_name(name),
            FormField::Entry(EntryField::Notes) => tr!("editor.label.notes"),
            FormField::Entry(EntryField::Username) => tr!("editor.label.user"),
            FormField::Entry(EntryField::Password) => tr!("editor.label.password"),
            FormField::Entry(EntryField::Url) => tr!("editor.label.address"),
            FormField::Entry(EntryField::OneTimeCode) => tr!("editor.label.key_for_codes"),
            FormField::Entry(EntryField::Expires) => tr!("editor.label.valid_until"),
            FormField::Tags => tr!("editor.label.tags"),
            FormField::File(_) => tr!("editor.label.file"),
            _ => tr!("editor.label.own_field"),
        }
    }
}

impl MainView {
    /// The name of a folder, or of the vault for one that is none.
    pub(super) fn folder_name_of(&self, id: &str, cx: &App) -> SharedString {
        let name = self.folder_name(id, cx);
        name.unwrap_or_else(|| self.vault_name())
    }

    /// The name of a folder, and nothing for the vault itself.
    pub(super) fn folder_name(&self, id: &str, cx: &App) -> Option<SharedString> {
        let vault = self.state.read(cx).open_vault()?;
        let root = &vault.snapshot().root;
        if id == root.id {
            return None;
        }
        find(root, id).map(folder_name)
    }
}

fn find<'a>(group: &'a crate::domain::VaultGroup, id: &str) -> Option<&'a str> {
    if group.id == id {
        return Some(&group.name);
    }
    group.groups.iter().find_map(|group| find(group, id))
}

/// Where the first word of `query` that is in `name` stands, in bytes.
fn found_in(name: &str, query: &str) -> std::ops::Range<usize> {
    for word in query.split_whitespace() {
        let word = word.to_lowercase();
        for (start, _) in name.char_indices() {
            let mut found = String::new();
            for (at, sign) in name[start..].char_indices() {
                found.extend(sign.to_lowercase());
                if found == word {
                    return start..start + at + sign.len_utf8();
                }
                if !word.starts_with(&found) {
                    break;
                }
            }
        }
    }
    0..0
}

/// The day an entry is valid until, as a sentence shows an example of it.
pub(super) fn an_example_of_a_day() -> String {
    let day = chrono::NaiveDate::from_ymd_opt(2027, 3, 31);
    day.map(|day| written_date(day, current_language()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::found_in;

    #[test]
    fn what_was_searched_for_is_marked_in_the_name() {
        assert_eq!(found_in("Testsysteme", "test"), 0..4);
        assert_eq!(found_in("Alte Verträge", "TRÄG"), 8..13);
        assert_eq!(found_in("Portale", "nord port"), 0..4);
        assert_eq!(found_in("Portale", "nord"), 0..0);
        assert_eq!(found_in("Portale", ""), 0..0);
    }
}
