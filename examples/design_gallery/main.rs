//! The design gallery: every component of the design system in every state
//! it offers, in the four modes, at both text sizes and in both languages.
//!
//! ```sh
//! cargo run --example design_gallery
//! ```
//!
//! One window, 1120 by 760. It starts the way the app starts, without the
//! app's state, windows and services: its own code reads no settings, no
//! vault and no clipboard. The text fields on its pages are the Kit's
//! inputs and keep the Kit's copy, cut and paste.
//! `docs/how-it-works/interface.md` says how to switch the mode, the text size
//! and the language, and how to save the pages as pictures.

mod about;
mod gallery;
mod hud;
mod main_window;
mod news;
mod pages;
mod pictures;
mod settings;
mod start;
#[cfg(test)]
mod tests;

use std::path::Path;

use ferrispass::app::assets::AppAssets;
use gpui::{
    AppContext as _, QuitMode, SharedString, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;

use gallery::Gallery;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.split_first() {
        None => {}
        Some((flag, [folder, words @ ..])) if flag == "--pictures" && !folder.is_empty() => {
            return save_pictures(Path::new(folder), words);
        }
        Some(_) => stop("usage: design_gallery [--pictures <folder> [words]]"),
    }

    let application = gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .with_assets(AppAssets::new());

    application.run(|cx| {
        gallery::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1120.), px(760.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from("FerrisPass design gallery")),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        cx.spawn(async move |cx| {
            cx.open_window(options, |window, cx| {
                let gallery = cx.new(|cx| Gallery::new(window, cx));
                cx.new(|cx| Root::new(gallery, window, cx))
            })
            .await
            .expect("failed to open the gallery window");
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
}

fn save_pictures(folder: &Path, words: &[String]) {
    let pictures = pictures::chosen(words).unwrap_or_else(|error| stop(&error));
    if let Err(error) = std::fs::create_dir_all(folder) {
        stop(&format!("{}: {error}", folder.display()));
    }
    let text_system = gpui_platform::current_platform(true).text_system();
    if let Err(error) = pictures::save(&pictures, folder, text_system) {
        stop(&error);
    }
}

fn stop(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(2);
}
