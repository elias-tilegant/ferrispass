//! The page about a version, and the line in the sidebar that leads to it.
//!
//! The page about 1.0 has the words that are in the app. The versions after it
//! are made up in `news_to_come.json`, so that there is always a page with a
//! security hole, one with something that could be lost and one with nothing
//! but small things. The real versions after 1.0.0 are left out here.

use std::path::PathBuf;
use std::rc::Rc;

use ferrispass::i18n::Language;
use ferrispass::news::{self, Before, Reader, Release, VaultFacts};
use ferrispass::tr;
use ferrispass::ui::ds::ActiveTokens as _;
use ferrispass::ui::ds::components::main_window::{
    EntryShape, HintLine, Tool, WindowGround, entry_width, sidebar_width,
};
use ferrispass::ui::ds::icons::FpIcon;
use ferrispass::ui::ds::tokens::dimension;
use ferrispass::ui::ds::typography::u;
use ferrispass::ui::vm::news::NewsPage;
use ferrispass::ui::windows::news::NewsSheet;
use ferrispass::update::{Trouble, UpdateInfo, UpdateStatus};
use gpui::{App, Div, ParentElement as _, ScrollHandle, SharedString, Styled as _, div, px};
use semver::Version;

use crate::main_window;
use crate::pages::caption;

macro_rules! moments {
    ($($moment:ident => $name:literal,)*) => {
        /// The page as somebody gets it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Moment {
            $($moment,)*
        }

        impl Moment {
            const ALL: &[Moment] = &[$(Moment::$moment,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$moment => $name,)*
                }
            }
        }
    };
}

moments! {
    Moved => "1.0 after 0.9",
    Started => "1.0 as the first version",
    Locked => "1.0 while every vault is locked",
    Loss => "something could be lost",
    Security => "a security hole was closed",
    Swept => "small corrections",
    Since => "several versions at once",
    There => "an update is there",
    Loads => "it loads",
    LoadsSomething => "it loads, and nobody knows how much",
    Ready => "it waits for the restart",
    Failed => "it could not be installed",
    Unresolved => "nobody knows which version is in its place",
    Offline => "GitHub does not answer",
}

/// The page about the version that runs.
pub const RUNNING: &[Moment] = &[
    Moment::Moved,
    Moment::Started,
    Moment::Locked,
    Moment::Loss,
    Moment::Security,
    Moment::Swept,
    Moment::Since,
];

/// The page about one that is not installed.
pub const OFFERED: &[Moment] = &[
    Moment::There,
    Moment::Loads,
    Moment::LoadsSomething,
    Moment::Ready,
    Moment::Failed,
    Moment::Unresolved,
    Moment::Offline,
];

/// How far each page is scrolled.
pub struct Samples {
    scroll: [ScrollHandle; Moment::ALL.len()],
}

impl Samples {
    pub fn new() -> Self {
        Self {
            scroll: std::array::from_fn(|_| ScrollHandle::new()),
        }
    }
}

fn words() -> Vec<Release> {
    let to_come = serde_json::from_str(include_str!("news_to_come.json"));
    let mut words = news::inside();
    words.retain(|release| release.version <= Version::new(1, 0, 0));
    words.extend(news::from_manifest(to_come.expect("words for the gallery")));
    words
}

fn language() -> Language {
    if &*rust_i18n::locale() == "de" {
        Language::German
    } else {
        Language::English
    }
}

fn page_of(moment: Moment) -> NewsPage {
    let open = [VaultFacts {
        trash: true,
        earlier_versions: true,
        master_password: true,
        sap: false,
        sharepoint: false,
    }];
    let reader = Reader {
        language: language(),
        vaults: if moment == Moment::Locked { &[] } else { &open },
    };
    let words = words();
    let after = |patch| Before::Version(Version::new(1, 0, patch));
    let (runs, before) = match moment {
        Moment::Moved | Moment::Locked => (0, Before::V0_9),
        Moment::Started => (0, Before::None),
        Moment::Loss => (1, after(0)),
        Moment::Security => (2, after(1)),
        Moment::Swept => (3, after(2)),
        Moment::Since => (3, after(0)),
        _ => return offered(moment, &words, reader),
    };
    let runs = Version::new(1, 0, runs);
    NewsPage::of(news::page(&runs, &before, &words, reader))
}

fn offered(moment: Moment, words: &[Release], reader: Reader<'_>) -> NewsPage {
    let info = serde_json::json!({ "version": "1.0.2", "notes": "", "pub_date": null });
    let info: UpdateInfo = serde_json::from_value(info).expect("an update");
    let failed = |trouble| UpdateStatus::InstallFailed {
        info: info.clone(),
        trouble,
        reason: String::new(),
        release_changed: false,
    };
    let loads = |progress| UpdateStatus::Downloading {
        info: info.clone(),
        progress,
    };
    let status = match moment {
        Moment::Loads => loads(0.42),
        Moment::LoadsSomething => loads(0.),
        Moment::Ready => UpdateStatus::ReadyToRestart(info.clone()),
        Moment::Failed => failed(Trouble::WrongPlace),
        Moment::Unresolved => failed(Trouble::Unresolved {
            kept: PathBuf::from("/Applications/.FerrisPass-previous-8c1f/FerrisPass.app"),
        }),
        Moment::Offline => failed(Trouble::NotReached),
        _ => UpdateStatus::Available(info.clone()),
    };
    let [runs, comes] = [0, 2].map(|patch| Version::new(1, 0, patch));
    let brings = |_: &UpdateInfo| news::brings(&runs, &comes, words, reader);
    let page = NewsPage::about_an_update(&status, &info, |_| true, brings);
    page.expect("a page")
}

/// The keys that are set at first.
fn keys() -> Vec<(Option<SharedString>, SharedString)> {
    let key = |sign: &'static str, name: &'static str| (Some(sign.into()), name.into());
    vec![
        key("⌃", "Control"),
        key("⌥", "Option"),
        key("⌘", "Command"),
        (None, "P".into()),
    ]
}

/// The line in the sidebar while the page of `moment` is open.
fn open_line(moment: Moment, title: SharedString) -> HintLine {
    let line = |words| HintLine::new("gallery-news-line", words).current(true);
    match moment {
        Moment::Failed | Moment::Unresolved | Moment::Offline => {
            line(tr!("main.update.failed")).failed()
        }
        _ if RUNNING.contains(&moment) => line(title).installed(),
        _ => line(title),
    }
}

/// The page in a window `width` by `height`.
pub fn window(
    samples: &Samples,
    window: &main_window::Samples,
    moment: Moment,
    (width, height): (f32, f32),
    cx: &App,
) -> Div {
    let page = Rc::new(page_of(moment));
    let text_size = px(cx.ds().text_size);
    let line = open_line(moment, page.title.clone());
    let sheet = |shape| {
        let scroll = &samples.scroll[moment as usize];
        NewsSheet::new(page, shape, scroll, |_, _, _| {}).keys(Some(keys()))
    };
    if moment == Moment::Locked {
        let shape = EntryShape::in_the_middle(px(width), text_size);
        return div()
            .flex_none()
            .flex()
            .w(px(width))
            .h(px(height))
            .bg(cx.ds().colors.bg_window.hsla)
            .child(sheet(shape).alone(true));
    }
    let side = sidebar_width(px(width), text_size);
    let room = entry_width(px(width), px(0.), Some(side));
    let shape = EntryShape::in_the_middle(room, text_size);
    let sidebar = main_window::sidebar_beside_a_page(window, cx).hint(line);
    main_window::framed(
        WindowGround::new(sheet(shape)).sidebar(side, sidebar),
        (width, height),
        cx,
    )
}

/// The line in each of its states, as wide as in the sidebar.
fn lines(cx: &App) -> Div {
    let new = || tr!("news.title", version = "1.0");
    let line = |id: &'static str, words: SharedString| HintLine::new(id, words);
    let version = "1.0.2";
    let hide = Tool::new("line-hide", FpIcon::Close, tr!("news.line.hide")).on_click(|_, _, _| {});
    let states = [
        (
            "what is new",
            line("line-new", new())
                .installed()
                .hide(hide)
                .on_click(|_, _, _| {}),
        ),
        (
            "its page is open",
            line("line-open", new()).installed().current(true),
        ),
        (
            "an update",
            line("line-there", tr!("main.update.install", version = version))
                .on_click(|_, _, _| {}),
        ),
        (
            "the page of the update is open",
            line(
                "line-offered",
                tr!("app_settings.updates.found", version = version),
            )
            .current(true),
        ),
        (
            "it loads",
            line("line-loads", tr!("main.update.loads", version = version)),
        ),
        (
            "it could not be installed",
            line("line-failed", tr!("main.update.failed"))
                .failed()
                .on_click(|_, _, _| {}),
        ),
        (
            "the page about that is open",
            line("line-failed-open", tr!("main.update.failed"))
                .failed()
                .current(true),
        ),
    ];
    main_window::on_the_ground(states, cx)
}

/// A page of the gallery: the line in its states, and a window for each
/// moment.
pub fn page(
    samples: &Samples,
    main: &main_window::Samples,
    moments: &'static [Moment],
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .children((moments == RUNNING).then(|| lines(cx)))
        .children(moments.iter().map(|moment| {
            div()
                .flex()
                .flex_col()
                .gap(u(dimension::SPACE_8))
                .child(caption(moment.name()))
                .child(window(samples, main, *moment, (1180., 760.), cx))
        }))
}
