//! The page as a whole, with the words of the versions that are in the app.
//! What it does in a window is tested with the main window and the shell.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext, div, px};
use semver::Version;

use super::*;
use crate::app::settings::TextSize;
use crate::news::{self, Before, Reader, VaultFacts};
use crate::ui::ds::components::main_window::{QuietVerb, entry_width, heard, sidebar_width};
use crate::ui::ds::components::probe;
use crate::ui::ds::text_size_points;

/// Everything there is, for somebody who comes from 0.9.
fn everything(language: Language) -> NewsPage {
    let vaults = [VaultFacts {
        trash: true,
        earlier_versions: true,
        master_password: true,
        sap: true,
        sharepoint: true,
    }];
    let reader = Reader {
        language,
        vaults: &vaults,
    };
    let words = news::inside();
    let before = Before::Unknown;
    crate::i18n::shown_in::with(language, || {
        NewsPage::of(news::page(&Version::new(1, 0, 0), &before, &words, reader))
    })
}

fn sheet(page: &Rc<NewsPage>, shape: EntryShape, alone: bool) -> NewsSheet {
    let keys = ["⌃", "⇧", "⌘"].map(|sign| (Some(sign.into()), "Umschalttaste".into()));
    NewsSheet::new(page.clone(), shape, &ScrollHandle::new(), |_, _, _| {})
        .alone(alone)
        .keys(Some(
            keys.into_iter()
                .chain([(None, "Leertaste".into())])
                .collect(),
        ))
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).expect(name)
}

/// The page as narrow as it gets and with much room, alone and beside the
/// sidebar, in both languages and both sizes of the text.
/// What stands on the axis stands on it in all of them, and nothing goes
/// beyond the column.
#[gpui::test]
fn the_edges_are_the_same_on_every_page(cx: &mut TestAppContext) {
    for language in [Language::English, Language::German] {
        let page = Rc::new(everything(language));
        for text_size in [TextSize::Standard, TextSize::Large].map(text_size_points) {
            // The smallest window beside its sidebar, which is wider with
            // large text.
            let least = {
                let sidebar = sidebar_width(px(900.), px(text_size));
                f32::from(entry_width(px(900.), px(0.), Some(sidebar)))
            };
            for (width, alone) in [(least, false), (1070., false), (900., true)] {
                let case = format!("{language:?} {text_size} {width}");
                let page = page.clone();
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(text_size));
                    let (width, text_size) = (px(width), px(text_size));
                    let shape = EntryShape::in_the_middle(width, text_size);
                    let sheet = sheet(&page, shape, alone);
                    div().w(width).h(px(3000.)).child(sheet).into_any_element()
                });
                let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);
                let axis = at(cx, "fp-news-title").left();
                for part in [
                    "fp-news-sentence",
                    "fp-thing-name",
                    "fp-thing-text",
                    "fp-picture",
                    "fp-news-row-text",
                ] {
                    assert!(near(at(cx, part).left(), axis), "{case}: {part}");
                }
                let side = u(QuietVerb::PADDING).to_pixels(px(text_size));
                let end = at(cx, "fp-news-zone").right() - side;
                assert!(near(at(cx, "fp-picture").right(), end), "{case}");
                for part in ["fp-news-title", "fp-news-sentence", "fp-news-row-text"] {
                    assert!(at(cx, part).right() <= end + px(1.), "{case}: {part}");
                }
                let last = at(cx, "fp-big-key-3").right();
                assert!(last <= end - px(12.), "{case}: the keys end at {last:?}");
                let body = at(cx, "fp-news-body");
                assert!(near(body.left(), px(width) - body.right()), "{case}");
            }
        }
    }
}

/// Tab goes from the top to the bottom, and every button does what stands on
/// it.
#[gpui::test]
fn every_button_does_what_it_says(cx: &mut TestAppContext) {
    let page = Rc::new(everything(Language::English));
    let done = Rc::new(RefCell::new(Vec::new()));
    let (does, drawn) = (done.clone(), page.clone());
    let cx = probe::window(cx, move |_, _| {
        let does = does.clone();
        let does = move |what, _: &mut Window, _: &mut App| does.borrow_mut().push(what);
        let sheet = NewsSheet::new(
            drawn.clone(),
            EntryShape::default(),
            &ScrollHandle::new(),
            does,
        );
        sheet.into_any_element()
    });
    let mut expected = vec![
        Does::Back,
        Does::Try(ThingId::QuickAccess),
        Does::Try(ThingId::Security),
    ];
    expected.extend(page.rows.iter().filter_map(|row| {
        let (open, _) = row.open.as_ref()?;
        Some(Does::Open(*open))
    }));
    expected.extend(
        page.earlier
            .iter()
            .map(|it| Does::Unfold(it.version.clone())),
    );
    expected.push(Does::AllVersions);
    for _ in &expected {
        cx.update(|window, cx| window.focus_next(cx));
        heard::press(cx, "enter");
    }
    assert_eq!(*done.borrow(), expected);
    assert_eq!(expected.len(), 3 + 2 + page.earlier.len() + 1);
}

/// Everything the page has to say is said, in both languages.
#[gpui::test]
fn voiceover_hears_the_whole_page(cx: &mut TestAppContext) {
    for language in [Language::English, Language::German] {
        let page = Rc::new(everything(language));
        let drawn = page.clone();
        let heard = heard::of(cx, move |_, _| {
            sheet(&drawn, EntryShape::default(), false).into_any_element()
        });
        let says = |text: &SharedString| {
            let texts = heard.iter().flat_map(heard::Heard::texts);
            texts.into_iter().any(|said| said.contains(&**text))
        };
        let mut texts = vec![page.title.clone()];
        texts.extend(page.sentence.clone());
        if let Some((label, changed)) = &page.changed {
            texts.push(label.clone());
            texts.extend(changed.iter().map(|change| change.says.clone()));
        }
        for thing in &page.things {
            texts.extend([thing.name.clone(), thing.text.clone()]);
            texts.extend(thing.button.iter().map(|button| button.name.clone()));
        }
        for row in &page.rows {
            texts.extend([row.label.clone(), row.text.clone()]);
            texts.extend(row.open.iter().map(|(_, button)| button.name.clone()));
        }
        for earlier in &page.earlier {
            texts.extend([earlier.version.clone(), earlier.headline.clone()]);
        }
        assert!(texts.len() > 25, "{language:?}: {}", texts.len());
        for text in texts {
            assert!(says(&text), "{language:?}: {text}");
        }
    }
}
