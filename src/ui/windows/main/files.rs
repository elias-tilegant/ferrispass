//! The files of the entry or of the version on the page: a quiet line for
//! each, with "Save As…" at its end.
//!
//! The panel, the writing and what a lock does to both are the service's
//! (`app/services/save_file.rs`). Here is which file a press means, and what
//! the line says of it: that it is being written, that it is saved, or why it
//! is not. That belongs to the page it was pressed on. When another one is
//! there by the time a file could not be saved, the head of the list says so.

use chrono::{DateTime, Utc};
use gpui::{App, ClickEvent, Context, SharedString, Window};

use super::entry::{On, PagePane, fact_line};
use super::versions::FromVersion;
use super::{MainView, Told, on};
use crate::app::services::save_file::{Ended, Step, Trouble, asks, save_as};
use crate::tr;
use crate::ui::ds::components::main_window::{
    Fact, Facts, QuietVerb, StateLine, VerbSize, in_a_sentence,
};
use crate::ui::vm::main::{EntryKey, FileLine, FileLines};

/// So many characters of a name are drawn in the head of the list, where the
/// reason, or the place something went to, is what somebody has to read. With
/// its quotes that is one line of a narrow list. VoiceOver reads out all of
/// them.
pub(super) const IN_A_SENTENCE: usize = 36;

/// Whose file it is, and which.
#[derive(Clone, PartialEq, Eq)]
struct Whose {
    key: EntryKey,
    version: Option<FromVersion>,
    file: u64,
}

/// A file somebody saves, or has just saved.
pub(super) struct OnItsWay {
    whose: Whose,
    name: SharedString,
    /// When the entry was changed last, at the press. A file of the same name
    /// that came later is another one.
    as_of: Option<DateTime<Utc>>,
    is: Is,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Is {
    /// The panel asks where, or comes up in a moment.
    Asked,
    Written,
    Saved,
    NotSaved(Trouble),
}

impl OnItsWay {
    pub(super) fn goes_on(&self) -> bool {
        matches!(self.is, Is::Asked | Is::Written)
    }
}

impl MainView {
    /// Whether a press on the page of `key` means the files that are there.
    fn means_the_files(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        version: Option<FromVersion>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match version {
            None => self.means_what_shows(click, key, window, cx),
            Some(_) => {
                self.is_meant(click, window, cx)
                    && self.version_shown() == version
                    && self.lines_of(key).is_some()
            }
        }
    }

    /// "Save As…" at `file`, as the line was drawn.
    pub(super) fn save_file(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        version: Option<FromVersion>,
        line: &FileLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.means_the_files(click, key, version, window, cx) {
            return;
        }
        let whose = Whose {
            key: key.clone(),
            version,
            file: line.id.number(),
        };
        let mut all = self.files.iter();
        // There is one panel, and no other file is read for nothing.
        if asks(cx) || all.any(|it| it.whose == whose && it.goes_on()) {
            return;
        }
        self.acted(window, cx);
        self.stop_waiting(cx);
        let id = &line.id;
        let from = version.map(|from| (from.number, from.seen));
        let state = self.state.read(cx);
        let file = state.file(key.as_str(), from, id.at, |name| id.is_of(name));
        let Some(file) = file else {
            // Another file has its place by now. The page shows that, and says
            // so at its top.
            self.tell(key, Told::HasChanged, cx);
            self.page_pane.update(cx, |pane, _| pane.begin_again());
            self.has_moved_under(click, cx);
            return self.leave_the_page(window, cx);
        };
        let as_of = self.lines_of(key).and_then(|files| files.as_of);
        self.files.retain(|it| it.whose != whose);
        self.files.push(OnItsWay {
            whose: whose.clone(),
            name: line.name.clone(),
            as_of,
            is: Is::Asked,
        });
        let view = cx.weak_entity();
        let hears = move |step, cx: &mut App| {
            let _ = view.update(cx, |view, cx| view.hears_of_a_file(&whose, step, cx));
        };
        save_as(file, self.window, hears, cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.back_to_the_list(click, window, cx);
    }

    fn hears_of_a_file(&mut self, whose: &Whose, step: Step, cx: &mut Context<Self>) {
        // A lock has forgotten it.
        let Some(at) = self.files.iter().position(|it| it.whose == *whose) else {
            return;
        };
        let has_its_line = self.has_a_line(&self.files[at]);
        let is = match step {
            Step::Writes => Some(Is::Written),
            Step::Ended(Ended::Saved(..)) => Some(Is::Saved),
            Step::Ended(Ended::Failed(why)) if has_its_line => Some(Is::NotSaved(why)),
            Step::Ended(Ended::Failed(why)) => {
                let whole = self.files[at].name.clone();
                let words = |file| tr!("save_file.not_saved", file = file, why = why.says());
                let in_short = words(in_a_sentence(&whole, IN_A_SENTENCE));
                self.set_news(Some(words(whole)), Some(in_short), cx);
                None
            }
            Step::Ended(Ended::Stopped) => None,
        };
        match is {
            Some(is) => self.files[at].is = is,
            None => drop(self.files.remove(at)),
        }
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// Whether the line of the file is on the page, and the entry is as it was
    /// at the press.
    fn has_a_line(&self, file: &OnItsWay) -> bool {
        let whose = &file.whose;
        let is_open = self.page_is_on_screen() && self.version_shown() == whose.version;
        self.lines_of(&whose.key).is_some_and(|files| {
            let mut lines = files.lines.iter();
            is_open && files.as_of == file.as_of && lines.any(|line| line.id.number() == whose.file)
        })
    }

    /// The lines, if they are those of the entry of `key`.
    fn lines_of(&self, key: &EntryKey) -> Option<&FileLines> {
        let page = self.vm.page_with_files()?;
        (page.key == *key).then_some(&page.files)
    }

    /// "7 more files".
    pub(super) fn more_files(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        version: Option<FromVersion>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.means_the_files(click, key, version, window, cx) {
            return;
        }
        let had = self.lines_of(key).map_or(0, |files| files.lines.len());
        self.vm.more_files();
        self.acted(window, cx);
        let first = self.lines_of(key).and_then(|files| files.lines.get(had));
        let first = first.map(|line| line.id.number());
        // The first of the new lines is there now.
        self.has_moved_under(click, cx);
        if first.is_none() {
            // A sync has taken the rest away, and this button is gone.
            return self.leave_the_page(window, cx);
        }
        self.page_pane.update(cx, |pane, cx| {
            pane.new_file.0 = first;
            if matches!(click, ClickEvent::Keyboard(_)) {
                window.focus(&pane.new_file.1, cx);
            }
            cx.notify();
        });
        self.back_to_the_list(click, window, cx);
    }

    /// The page has moved under the mouse, and the second half of a double
    /// click does not mean what is there now.
    fn has_moved_under(&self, click: &ClickEvent, cx: &mut Context<Self>) {
        if matches!(click, ClickEvent::Mouse(_)) {
            let now = cx.background_executor().now();
            self.page_pane.update(cx, |pane, _| pane.waits_again(now));
        }
    }
}

impl On<'_> {
    /// The quiet lines of the page, the files at their end.
    pub(super) fn facts_and_files(&self, pane: &PagePane) -> Option<Facts> {
        let facts = self.page.facts.iter().map(fact_line);
        let version = self.main.version_shown();
        let files = &self.page.files;
        let lines = files.lines.iter().enumerate();
        let lines = lines.map(|(at, line)| self.file_line(at == 0, line, version, pane));
        let more = files.more.clone().map(|words| {
            let key = self.page.key.clone();
            Fact::more(
                QuietVerb::new("main-more-files", words)
                    .size(VerbSize::Field)
                    .on_click(on(self.this, move |main, click, window, cx| {
                        main.more_files(click, &key, version, window, cx);
                    })),
            )
        });
        let all: Vec<Fact> = facts.chain(lines).chain(more).collect();
        (!all.is_empty()).then(|| Facts::new("main-facts", self.shape, all))
    }

    fn file_line(
        &self,
        is_first: bool,
        line: &FileLine,
        version: Option<FromVersion>,
        pane: &PagePane,
    ) -> Fact {
        let number = line.id.number();
        let whose = Whose {
            key: self.page.key.clone(),
            version,
            file: number,
        };
        let as_of = self.page.files.as_of;
        let mut all = self.main.files.iter();
        let is = all.find(|it| it.whose == whose && (it.goes_on() || it.as_of == as_of));
        let label = is_first.then(|| tr!("versions.part.files"));
        let mut fact = Fact::file(label.unwrap_or_default(), line.name.clone());
        if line.is_empty {
            fact = fact.aside(tr!("save_file.empty"));
        }
        match is.map(|it| it.is) {
            Some(Is::Saved) => {
                let says = tr!("save_file.saved_says", file = line.name);
                fact = fact.done(("main-file-saved", number), tr!("save_file.saved"), says);
            }
            Some(Is::NotSaved(why)) => {
                let words = tr!("save.not_saved", why = why.says());
                fact = fact.under(StateLine::asks(("main-file-not-saved", number), words));
            }
            Some(Is::Asked | Is::Written) | None => {}
        }
        let words = match is.map(|it| it.is) {
            Some(Is::Written) => tr!("main.edit.on_its_way"),
            _ if self.shape.narrow() => tr!("save_file.save_as_short"),
            _ => tr!("save_file.save_as"),
        };
        let named = tr!("save_file.save_named", file = line.name);
        let mut verb = QuietVerb::new(("main-save-file", number), named)
            .always_short(words)
            // As high as its row, so that two of them do not overlap.
            .size(VerbSize::Field)
            .busy(is.is_some_and(OnItsWay::goes_on))
            .on_click(on(self.this, {
                let (key, line) = (self.page.key.clone(), line.clone());
                move |main, click, window, cx| {
                    main.save_file(click, &key, version, &line, window, cx);
                }
            }));
        if pane.new_file.0 == Some(number) {
            verb = verb.focus_handle(pane.new_file.1.clone());
        }
        fact.verb(verb)
    }
}
