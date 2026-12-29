//! The page put together from its parts. It knows no vault and no window, so
//! the design gallery draws it as well.

use std::rc::Rc;

use gpui::{
    App, ElementId, FocusHandle, IntoElement, RenderOnce, ScrollHandle, SharedString, Window,
};

use crate::news::{Act, Open, ThingId};
use crate::tr;
use crate::ui::ds::components::Holds;
use crate::ui::ds::components::main_window::{EntryShape, MainAction, QuietVerb, VerbTone};
use crate::ui::ds::components::news::{
    BigThing, HoleNotice, KeysChanged, NewsAct, NewsColumn, NewsHead, NewsRow, OlderVersion,
    OlderVersions, Picture,
};
use crate::ui::ds::components::{FerrisMoment, Snag};
use crate::ui::vm::news::{Ferris, NewsPage, Row, Thing};

/// What somebody can press on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    Back,
    Act(Act),
    Try(ThingId),
    Open(Open),
    /// Shows what a version before has brought, or no longer.
    Unfold(SharedString),
    AllVersions,
}

type Doing = Rc<dyn Fn(Does, &mut Window, &mut App)>;

/// The keys of a shortcut: the sign and the name of each, or a letter alone.
type Keys = Vec<(Option<SharedString>, SharedString)>;

#[derive(IntoElement)]
pub struct NewsSheet {
    page: Rc<NewsPage>,
    shape: EntryShape,
    scroll: ScrollHandle,
    does: Doing,
    alone: bool,
    covered: bool,
    title: Option<FocusHandle>,
    unfolded: Option<SharedString>,
    older: Vec<FocusHandle>,
    keys: Option<Keys>,
}

impl NewsSheet {
    pub fn new(
        page: Rc<NewsPage>,
        shape: EntryShape,
        scroll: &ScrollHandle,
        does: impl Fn(Does, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            page,
            shape,
            scroll: scroll.clone(),
            does: Rc::new(does),
            alone: false,
            covered: false,
            title: None,
            unfolded: None,
            older: Vec::new(),
            keys: None,
        }
    }

    /// It has the whole window, as the lock screen has.
    pub fn alone(mut self, alone: bool) -> Self {
        self.alone = alone;
        self
    }

    /// Something of the app lies over it, so nobody on it moves.
    pub fn covered(mut self, covered: bool) -> Self {
        self.covered = covered;
        self
    }

    pub fn title_focus(mut self, focus: &FocusHandle) -> Self {
        self.title = Some(focus.clone());
        self
    }

    /// Which version is unfolded, and the stop for Tab of each.
    pub fn older(mut self, unfolded: Option<SharedString>, focus: Vec<FocusHandle>) -> Self {
        (self.unfolded, self.older) = (unfolded, focus);
        self
    }

    /// The shortcut that is set. Without one there is no picture of it.
    pub fn keys(mut self, keys: Option<Keys>) -> Self {
        self.keys = keys;
        self
    }

    /// A press that does `does`.
    fn on<E: 'static>(&self, does: Does) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let doing = self.does.clone();
        move |_, window, cx| doing(does.clone(), window, cx)
    }

    fn act(&self, act: Act, words: &SharedString) -> NewsAct {
        let mut button = MainAction::new("news-act", self.shape, words.clone())
            .on_click(self.on(Does::Act(act)));
        button = match act {
            Act::Install => button,
            // It locks everything, so no key does it by accident.
            Act::Restart => button.keys(""),
            Act::Again | Act::ShowCopy => button.calm(true),
        };
        NewsAct::button(self.shape, button)
    }

    fn ferris(&self) -> Option<FerrisMoment> {
        let him = match self.page.ferris? {
            Ferris::OnTheChest => FerrisMoment::back_to_where_you_were("news-ferris", Holds::Key),
            Ferris::CarriesTheChest => FerrisMoment::moved_house("news-ferris"),
            Ferris::Sweeps => FerrisMoment::swept("news-ferris"),
            // He fills his picture up to its upper edge, and the first line of
            // the window is close above a head with two short lines.
            Ferris::TriesThePlug => {
                FerrisMoment::beside("news-ferris", Snag::NoConnection).width(90.)
            }
        };
        Some(him.covered(self.covered))
    }

    fn thing(&self, thing: &Thing) -> BigThing {
        let picture = match thing.id {
            Some(ThingId::QuickAccess) => self.keys.clone().map(Picture::Keys),
            Some(ThingId::Security) => Some(Picture::Entries),
            None => None,
        };
        let id = match thing.id {
            Some(ThingId::QuickAccess) => ElementId::from("news-quick-access"),
            Some(ThingId::Security) => "news-security".into(),
            None => named("news-thing", &thing.name),
        };
        let (name, text) = (thing.name.clone(), thing.text.clone());
        let big = BigThing::new(id.clone(), self.shape, name, text, &self.scroll).picture(picture);
        match (&thing.button, thing.id) {
            (Some(button), Some(what)) => big.verb(
                QuietVerb::new((id, "verb"), button.name.clone())
                    .always_short(button.words.clone())
                    .on_click(self.on(Does::Try(what))),
            ),
            _ => big,
        }
    }

    fn row(&self, at: usize, row: &Row) -> NewsRow {
        // The labels are words of a language, and two of them can be the same.
        let id = ElementId::from(("news-row", at));
        let line = NewsRow::new(id.clone(), self.shape, row.label.clone(), row.text.clone());
        match &row.open {
            Some((open, button)) => line.verb(
                QuietVerb::new((id, "verb"), button.name.clone())
                    .always_short(button.words.clone())
                    .on_click(self.on(Does::Open(*open))),
                &self.scroll,
            ),
            None => line,
        }
    }

    fn versions(&self) -> OlderVersions {
        let versions = (self.page.earlier.iter().enumerate()).map(|(at, earlier)| {
            let version = &earlier.version;
            let is_open = self.unfolded.as_ref() == Some(version);
            OlderVersion::new(
                named("news-version", version),
                version.clone(),
                earlier.headline.clone(),
            )
            .date(earlier.date.clone())
            .texts(earlier.texts.clone(), is_open)
            .focus_handle(self.older.get(at).cloned())
            .on_click(self.on(Does::Unfold(version.clone())))
        });
        OlderVersions::new(self.shape, tr!("news.label.earlier"), &self.scroll)
            .versions(versions)
            .all(
                QuietVerb::new("news-all-versions", tr!("news.all_versions"))
                    .leads_out()
                    .on_click(self.on(Does::AllVersions)),
            )
    }
}

fn named(what: &str, name: &SharedString) -> ElementId {
    ElementId::Name(format!("{what}-{name}").into())
}

impl RenderOnce for NewsSheet {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (page, shape) = (self.page.clone(), self.shape);
        let mut head = NewsHead::new("news-head", shape, page.title.clone())
            .sentence(page.sentence.clone())
            .path(page.path.clone())
            .figure(self.ferris());
        if let Some(focus) = &self.title {
            head = head.focus_handle(focus);
        }
        let act = page.act.as_ref().map(|(act, words)| self.act(*act, words));
        let loads = page
            .loads
            .as_ref()
            .map(|loads| NewsAct::loads("news-loads", shape, loads.words.clone(), loads.percent));
        let notices = (page.notices.iter().enumerate()).map(|(at, notice)| {
            let says = if notice.is_open {
                tr!("news.hole.is_open")
            } else {
                tr!("news.hole.is_closed")
            };
            HoleNotice::new(
                ("news-hole", at),
                shape,
                notice.is_open,
                says,
                notice.title.clone(),
            )
            .texts(notice.texts.iter().cloned())
            .to_do(notice.to_do.clone())
        });
        let to_do = page.to_do.as_ref().map(|row| {
            NewsRow::new("news-to-do", shape, row.label.clone(), row.text.clone()).strong()
        });
        let changed = page.changed.as_ref().map(|(label, changed)| {
            let rows = KeysChanged::new("news-changed", shape, label.clone());
            changed.iter().fold(rows, |rows, change| {
                rows.row(
                    change.keys.clone(),
                    change.text.clone(),
                    change.says.clone(),
                )
            })
        });
        let things = page.things.iter().map(|thing| self.thing(thing));
        let rows = (page.rows.iter().enumerate()).map(|(at, row)| self.row(at, row));
        // A page without any is one about an update, which has its own place
        // on the web, or about a version nothing is known before.
        let versions = (!page.earlier.is_empty()).then(|| self.versions());
        let back = QuietVerb::new("news-back", tr!("common.back"))
            .tone(VerbTone::Secondary)
            .keys("escape")
            .on_click(self.on(Does::Back));
        NewsColumn::new("news", page.title.clone(), shape, &self.scroll)
            .alone(self.alone)
            .back(back)
            .child(head)
            .children(act)
            .children(loads)
            .children(notices)
            .children(to_do)
            .children(changed)
            .children(things)
            .children(rows)
            .children(versions)
    }
}
