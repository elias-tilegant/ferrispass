//! The pages as pictures, drawn without a window:
//!
//! ```sh
//! cargo run --example design_gallery -- --pictures /tmp/after settings dark
//! ```
//!
//! `light`, `dark`, `light-contrast`, `dark-contrast`, `13`, `15`, `en` and
//! `de` say how a page is drawn, and any other word is looked for in the names
//! of the pages. If no word says how, each page is drawn in the two looks of
//! [`USUAL`]. Between them they have light and dark, both text sizes and both
//! languages.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use ferrispass::app::assets::AppAssets;
use ferrispass::app::settings::TextSize;
use ferrispass::i18n::Language;
use ferrispass::ui::ds::ActiveTokens as _;
use ferrispass::ui::ds::Mode;
use ferrispass::ui::ds::tokens::dimension;
use ferrispass::ui::ds::typography::{TextStyle, TextStyled as _, u};
use gpui::{
    AnyWindowHandle, AppContext as _, Context, HeadlessAppContext, IntoElement, ParentElement as _,
    Pixels, PlatformTextSystem, Render, Styled as _, Window, div, px, size,
};
use gpui_component::Root;

use crate::gallery::{self, Ground, Look};
use crate::pages::{self, Page, Samples};

const MODES: [(&str, Mode); 4] = [
    ("light", Mode::Light),
    ("dark", Mode::Dark),
    ("light-contrast", Mode::LightHc),
    ("dark-contrast", Mode::DarkHc),
];
const SIZES: [(&str, TextSize); 2] = [("13", TextSize::Standard), ("15", TextSize::Large)];

const USUAL: [[&str; 3]; 2] = [["light", "13", "en"], ["dark", "15", "de"]];

/// Wide enough for the widest page, the main window at 1180 points, at text
/// size 13.
const WIDTH: f32 = 1240.0;

/// How much of a page one picture shows, in points. A taller page takes several
/// pictures: they stay readable, and Metal draws nothing above 16384 pixels.
const HEIGHT: f32 = 1600.0;

/// How much two neighboring pictures of a tall page share at least, so that a
/// button or a line of text cut by the edge is whole in one of them.
pub const OVERLAP: f32 = 120.0;

/// Pixels for each point, as on a Mac screen.
pub const SCALE: f32 = 2.0;

/// The page in the look, and the name of its file without the ending. If the
/// page takes several files, each gets a number after the name.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub page: Page,
    pub look: Look,
    pub name: String,
}

/// What a page is called in the names of the files and on the command line.
fn name_of(page: Page) -> &'static str {
    page.selector().trim_start_matches("gallery-")
}

/// Every look, each with its three words.
fn looks() -> impl Iterator<Item = ([&'static str; 3], Look)> {
    MODES.into_iter().flat_map(|(mode_word, mode)| {
        SIZES.into_iter().flat_map(move |(size_word, text_size)| {
            Language::ALL.into_iter().map(move |language| {
                let look = Look {
                    mode,
                    text_size,
                    language,
                    ground: Ground::Patina,
                };
                ([mode_word, size_word, language.code()], look)
            })
        })
    })
}

/// The pictures the words ask for. An unknown word is an error that lists the
/// pages.
pub fn chosen(words: &[String]) -> Result<Vec<Picture>, String> {
    let (how, names): (Vec<&str>, Vec<&str>) = words
        .iter()
        .map(String::as_str)
        .partition(|word| looks().any(|(known, _)| known.contains(word)));
    // Every name contains the empty word that an unset variable leaves behind.
    if let Some(unknown) = names.iter().find(|name| {
        name.is_empty() || !Page::ALL.iter().any(|page| name_of(*page).contains(**name))
    }) {
        let pages: Vec<&str> = Page::ALL.iter().map(|page| name_of(*page)).collect();
        return Err(format!(
            "no page is called \"{unknown}\". These are the pages:\n{}",
            pages.join("\n")
        ));
    }

    let unnamed = |place: usize| !looks().any(|(known, _)| how.contains(&known[place]));
    let wanted = |known: [&'static str; 3]| {
        if how.is_empty() {
            return USUAL.contains(&known);
        }
        // What nobody named is drawn both ways, but more contrast has to be
        // asked for.
        known.iter().enumerate().all(|(place, word)| {
            how.contains(word) || (unnamed(place) && !word.ends_with("-contrast"))
        })
    };
    let pages = Page::ALL
        .iter()
        .copied()
        .filter(|page| names.is_empty() || names.iter().any(|name| name_of(*page).contains(name)));
    Ok(pages
        .flat_map(|page| {
            looks()
                .filter(|(known, _)| wanted(*known))
                .map(move |(known, look)| Picture {
                    page,
                    look,
                    name: format!("{}_{}", name_of(page), known.join("_")),
                })
        })
        .collect())
}

/// Draws the pictures, saves them in `folder` and prints the path of each.
pub fn save(
    pictures: &[Picture],
    folder: &Path,
    text_system: Arc<dyn PlatformTextSystem>,
) -> Result<(), String> {
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(AppAssets::new()),
        gpui_platform::current_headless_renderer,
    );
    cx.allow_parking();
    cx.update(gallery::init);
    for picture in pictures {
        // The height of the window does not matter to the page, so a tiny one
        // is enough to measure it.
        let measured = Drawn::new(&mut cx, picture, px(1.))?;
        let height = measured.page_height.get().ceil();
        measured.close(&mut cx)?;

        let drawn = Drawn::new(&mut cx, picture, height.min(px(HEIGHT)))?;
        let tops = tops(height);
        for (at, top) in tops.iter().enumerate() {
            let file = folder.join(match tops.len() {
                1 => format!("{}.png", picture.name),
                _ => format!("{}_{}.png", picture.name, at + 1),
            });
            drawn.save(&mut cx, *top, &file)?;
            println!("{}", file.display());
        }
        drawn.close(&mut cx)?;
    }
    Ok(())
}

/// Where on a page of this height each of its pictures begins. The last one
/// ends where the page ends.
pub fn tops(height: Pixels) -> Vec<Pixels> {
    let mut top = px(0.);
    let mut tops = vec![top];
    while top + px(HEIGHT) < height {
        top = (top + px(HEIGHT - OVERLAP)).min(height - px(HEIGHT));
        tops.push(top);
    }
    tops
}

/// A page in a window nobody sees.
struct Drawn {
    window: AnyWindowHandle,
    /// Where on the page the window begins.
    top: Rc<Cell<Pixels>>,
    page_height: Rc<Cell<Pixels>>,
}

impl Drawn {
    fn new(cx: &mut HeadlessAppContext, picture: &Picture, height: Pixels) -> Result<Self, String> {
        let Picture { page, look, .. } = *picture;
        let grown = ferrispass::ui::ds::text_size_points(look.text_size)
            / ferrispass::ui::ds::text_size_points(TextSize::Standard);
        let top = Rc::new(Cell::new(px(0.)));
        let page_height = Rc::new(Cell::new(px(0.)));
        let (sheet_top, sheet_height) = (top.clone(), page_height.clone());
        let window = cx
            .open_window(size(px(WIDTH * grown).ceil(), height), |window, cx| {
                look.apply(cx);
                let samples = Samples::new(window, cx);
                let sheet = cx.new(|_| Sheet {
                    page,
                    samples,
                    top: sheet_top,
                    height: sheet_height,
                });
                cx.new(|cx| Root::new(sheet, window, cx))
            })
            .map_err(|error| format!("no window: {error:#}"))?
            .into();
        cx.simulate_window_scale_factor_change(window, SCALE);
        let drawn = Self {
            window,
            top,
            page_height,
        };
        drawn.draw(cx)?;
        Ok(drawn)
    }

    /// Draws three frames, because some parts take their place from the frame
    /// before.
    fn draw(&self, cx: &mut HeadlessAppContext) -> Result<(), String> {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .map_err(|error| format!("not drawn: {error:#}"))?;
        }
        Ok(())
    }

    /// Saves the part of the page that begins at `top`.
    fn save(&self, cx: &mut HeadlessAppContext, top: Pixels, file: &Path) -> Result<(), String> {
        self.top.set(top);
        self.draw(cx)?;
        cx.capture_screenshot(self.window)
            .and_then(|image| Ok(image.save(file)?))
            .map_err(|error| format!("{}: {error:#}", file.display()))
    }

    fn close(self, cx: &mut HeadlessAppContext) -> Result<(), String> {
        cx.update_window(self.window, |_, window, _| window.remove_window())
            .map_err(|error| format!("not closed: {error:#}"))
    }
}

/// A page by itself, without the bar and the list beside it.
struct Sheet {
    page: Page,
    samples: Samples,
    top: Rc<Cell<Pixels>>,
    height: Rc<Cell<Pixels>>,
}

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.ds().colors;
        let height = self.height.clone();
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(colors.bg_window.hsla)
            .text_color(colors.text_primary.hsla)
            .text_style(TextStyle::Body)
            .on_children_prepainted(move |children, _, _| height.set(children[0].size.height))
            .child(
                div()
                    .absolute()
                    .top(-self.top.get())
                    .left_0()
                    .w_full()
                    .p(u(dimension::SPACE_24))
                    .child(pages::page(self.page, &self.samples, cx)),
            )
    }
}
