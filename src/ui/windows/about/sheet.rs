//! A page of the small window put together from its parts. It knows no window
//! and does nothing itself, so the design gallery draws it as well.

use std::rc::Rc;

use gpui::{
    App, FocusHandle, IntoElement, RenderOnce, ScrollHandle, SharedString, Styled as _,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _,
};

use crate::about::{Libraries, Part, paragraphs};
use crate::tr;
use crate::ui::ds::components::FerrisMoment;
use crate::ui::ds::components::about::{
    AboutPage, AboutRow, LibraryList, LicenseText, ReportWay, VersionButton, VersionLine,
};
use crate::ui::ds::components::start::{Stage, StartFrame};
use crate::ui::ds::typography::u;
use crate::ui::vm::about::{self as vm, Leads, Page, Row};

/// What somebody can press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Back,
    CopyVersion,
    /// The row with this number was pressed.
    Leads(usize, Leads),
}

type Doing = Rc<dyn Fn(Does, &mut Window, &mut App)>;

/// What is on a page. Made when the page opens, and not for every frame: a list
/// has hundreds of names, and a license a hundred paragraphs.
#[derive(Clone)]
pub struct Content {
    pub page: Page,
    title: SharedString,
    lead: Option<SharedString>,
    pub rows: Rc<[Row]>,
    text: Rc<[SharedString]>,
}

impl Content {
    /// `None` for a library that is not in the list, or without one.
    pub fn of(page: Page, libraries: Option<&Libraries>) -> Option<Self> {
        let (title, lead) = match page {
            Page::About => ("FerrisPass".into(), Some(tr!("about.what"))),
            Page::Report => (tr!("about.report.title"), Some(tr!("about.report.lead"))),
            Page::Licenses => (
                tr!("about.licenses.title"),
                Some(tr!("about.licenses.lead")),
            ),
            Page::License(part) => (part.name().into(), Some(vm::license_of(part))),
            Page::Libraries => {
                libraries?;
                (tr!("about.licenses.others"), None)
            }
            Page::Library(at) => {
                let library = libraries?.all().get(at)?;
                let license = vm::license_of_library(library);
                (library.name.clone().into(), Some(license))
            }
        };
        let rows = match (page, libraries) {
            (Page::About, _) => vm::first_page().into(),
            (Page::Licenses, list) => vm::licenses(list.is_some()).into(),
            (Page::Libraries, Some(list)) => vm::libraries(list).into(),
            _ => Rc::default(),
        };
        let text = match (page, libraries) {
            (Page::License(part), _) => license(part),
            (Page::Library(at), Some(list)) => {
                let library = list.all().get(at)?;
                let texts = list.texts(library).flat_map(|text| paragraphs(text));
                texts.map(SharedString::from).collect()
            }
            _ => Rc::default(),
        };
        Some(Self {
            page,
            title,
            lead,
            rows,
            text,
        })
    }

    /// How many rows somebody can go to with the arrow keys.
    pub fn stops(&self) -> usize {
        match self.page {
            Page::Report => vm::ways_to_report().len(),
            _ => self.rows.len(),
        }
    }

    /// Whether the page is one long text.
    pub fn is_a_text(&self) -> bool {
        !self.text.is_empty()
    }
}

fn license(part: Part) -> Rc<[SharedString]> {
    let paragraphs = paragraphs(part.license()).into_iter();
    paragraphs.map(SharedString::from).collect()
}

#[derive(IntoElement)]
pub struct AboutSheet {
    content: Content,
    version: SharedString,
    line: SharedString,
    copied: bool,
    scroll: ScrollHandle,
    list: UniformListScrollHandle,
    title: Option<FocusHandle>,
    rows: Vec<FocusHandle>,
    /// What has the keyboard in the long list, and the row it is for.
    library: Option<(FocusHandle, usize)>,
    behind: Option<gpui::AnyElement>,
    does: Doing,
}

impl AboutSheet {
    /// `version` is "Version 1.0", and `line` what is copied for a report.
    pub fn new(
        content: Content,
        version: SharedString,
        line: SharedString,
        does: impl Fn(Does, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            content,
            version,
            line,
            copied: false,
            scroll: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            title: None,
            rows: Vec::new(),
            library: None,
            behind: None,
            does: Rc::new(does),
        }
    }

    /// "Copied" stands where the version was pressed.
    pub fn copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// Where the page is scrolled to: the long list has a handle of its own.
    pub fn scroll(mut self, page: &ScrollHandle, list: &UniformListScrollHandle) -> Self {
        (self.scroll, self.list) = (page.clone(), list.clone());
        self
    }

    /// What has the keyboard on the page: the title when it opens, then a row.
    pub fn focus(mut self, title: &FocusHandle, rows: &[FocusHandle]) -> Self {
        (self.title, self.rows) = (Some(title.clone()), rows.to_vec());
        self
    }

    /// The same in the long list: it has the keyboard for the row with this
    /// number.
    pub fn library(mut self, list: &FocusHandle, meant: usize) -> Self {
        self.library = Some((list.clone(), meant));
        self
    }

    /// What lies behind everything, such as the strip that moves the window.
    pub fn behind(mut self, behind: impl IntoElement) -> Self {
        self.behind = Some(behind.into_any_element());
        self
    }
}

fn row(at: usize, row: &Row, focus: Option<&FocusHandle>, does: &Doing) -> AboutRow {
    let (leads, does) = (row.leads, does.clone());
    let made = AboutRow::new(("about-row", at), row.title.clone());
    let made = match (leads, row.says.clone()) {
        (Leads::Out(_), Some(site)) => made.leads_out(site, tr!("about.leaves")),
        (_, Some(says)) => made.under(says),
        (_, None) => made,
    };
    made.when_some(focus, |row, focus| row.focus_handle(focus))
        .on_click(move |_, window, cx| does(Does::Leads(at, leads), window, cx))
}

impl RenderOnce for AboutSheet {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (content, does) = (self.content, self.does);
        let copied = self.copied.then(|| tr!("about.copied"));
        let copies = {
            let does = does.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                does(Does::CopyVersion, window, cx)
            }
        };
        let list = self.list.0.borrow().base_handle.clone();
        let is_the_list = content.page == Page::Libraries;
        let scroll = if is_the_list { &list } else { &self.scroll };
        let mut page = AboutPage::new("about", content.title.clone(), scroll);
        if let Some(lead) = content.lead {
            page = page.lead(lead);
        }
        if let Some(title) = &self.title {
            page = page.title_focus(title);
        }
        let focus = |at: usize| self.rows.get(at);
        let rows = || {
            let rows = content.rows.iter().enumerate();
            rows.map(|(at, one)| row(at, one, focus(at), &does))
        };
        let page = match content.page {
            Page::About => {
                let version =
                    VersionButton::new("about-version", self.version, tr!("about.version_copies"));
                page.under_ferris(version.copied(copied).on_click(copies))
                    .rows(rows())
                    .foot(tr!("about.whose"))
            }
            Page::Report => {
                let line = VersionLine::new(
                    "about-line",
                    self.line,
                    tr!("about.report.helps"),
                    tr!("about.copy"),
                );
                let ways = vm::ways_to_report().into_iter().enumerate();
                let ways = ways.map(|(at, way)| {
                    let does = does.clone();
                    let id = ("about-way", at);
                    ReportWay::new(id, way.title, way.site, tr!("about.leaves"))
                        .says(way.says)
                        .when_some(focus(at), |way, focus| way.focus_handle(focus))
                        .on_click(move |_, window, cx| does(Does::Leads(at, way.leads), window, cx))
                });
                page.child(line.copied(copied).on_click(copies)).rows(ways)
            }
            Page::Licenses => page.child(div().h(u(14.))).rows(rows()),
            Page::Libraries => {
                let (all, opens) = (content.rows.clone(), content.rows.clone());
                let clicks = does.clone();
                let one = move |at: usize| row(at, &all[at], None, &clicks);
                let count = content.rows.len();
                let list =
                    LibraryList::new("about-libraries", content.title, count, one, &self.list);
                let does = does.clone();
                page.scrolls(list.when_some(self.library, |list, (focus, meant)| {
                    list.keys(&focus, meant, move |at, window, cx| {
                        if let Some(row) = opens.get(at) {
                            does(Does::Leads(at, row.leads), window, cx);
                        }
                    })
                }))
            }
            Page::License(_) | Page::Library(_) => {
                page.scrolls(LicenseText::new("about-text", content.text, &self.scroll))
            }
        };
        let is_first = content.page == Page::About;
        let stage = if is_first { Stage::About } else { Stage::Low };
        StartFrame::new(stage, page)
            .when(is_first, |frame| {
                frame.scene(FerrisMoment::at_home("about-ferris"))
            })
            .when_some(self.behind, |frame, behind| frame.behind(behind))
            .when(!is_first, |frame| {
                frame.back(tr!("common.back"), move |_, window, cx| {
                    does(Does::Back, window, cx)
                })
            })
    }
}
