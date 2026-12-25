//! The small window "About FerrisPass", page by page. The versions and the
//! list of libraries are made up, the licenses are the ones of the app.

use ferrispass::about::{Libraries, Part, version_line};
use ferrispass::ui::ds::components::about::WINDOW;
use ferrispass::ui::ds::typography::u;
use ferrispass::ui::vm::about::{self as vm, Page};
use ferrispass::ui::windows::about::{AboutSheet, Content};
use gpui::{
    Div, InteractiveElement as _, ParentElement as _, ScrollHandle, Styled as _,
    UniformListScrollHandle, div, px,
};
use semver::Version;

use crate::pages::caption;

const LIST: &str = r#"{
    "libraries": [
        {"name": "accesskit", "version": "0.24.0", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "adler2", "version": "2.0.1", "license": "0BSD OR MIT OR Apache-2.0", "texts": [0]},
        {"name": "aead", "version": "0.5.2", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "aes", "version": "0.8.4", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "ahash", "version": "0.8.12", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "aho-corasick", "version": "1.1.4", "license": "Unlicense OR MIT", "texts": [0]},
        {"name": "aligned-vec", "version": "0.6.4", "license": "MIT", "texts": [0]},
        {"name": "allocator-api2", "version": "0.2.21", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "anyhow", "version": "1.0.102", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "arboard", "version": "3.6.1", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "argon2", "version": "0.5.3", "license": "MIT OR Apache-2.0", "texts": [0]},
        {"name": "arrayref", "version": "0.3.9", "license": "BSD-2-Clause", "texts": [0]}
    ],
    "texts": ["The MIT License (MIT)\n\nCopyright (c) 2026 Nils Weiss\n\nPermission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction.\n\nThe software is provided \"as is\", without warranty of any kind."]
}"#;

/// The window at one moment. `true` stands for "Copied".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment(pub &'static str, pub Page, pub bool);

pub const ALL: &[Moment] = &[
    Moment("about", Page::About, false),
    Moment("about-copied", Page::About, true),
    Moment("report", Page::Report, false),
    Moment("report-copied", Page::Report, true),
    Moment("licenses", Page::Licenses, false),
    Moment("licenses-without-the-list", Page::Licenses, false),
    Moment("gpl", Page::License(Part::FerrisPass), false),
    Moment("lucide", Page::License(Part::Lucide), false),
    Moment("libraries", Page::Libraries, false),
    Moment("library", Page::Library(2), false),
];

/// The window with nothing behind it, as large as what it is put into.
pub fn window(moment: Moment, scroll: &ScrollHandle, list: &UniformListScrollHandle) -> AboutSheet {
    let Moment(name, page, copied) = moment;
    let libraries = Libraries::parse(LIST.as_bytes());
    let libraries = libraries.filter(|_| name != "licenses-without-the-list");
    let content = Content::of(page, libraries.as_ref()).expect("a page");
    let version = Version::parse("1.0.0").expect("a version");
    let line = version_line(&version, Some("27.2")).into();
    AboutSheet::new(content, vm::version(&version), line, |_, _, _| {})
        .copied(copied)
        .scroll(scroll, list)
}

/// Where each page is scrolled to.
pub struct Samples(Vec<(ScrollHandle, UniformListScrollHandle)>);

impl Samples {
    pub fn new() -> Self {
        Self(ALL.iter().map(|_| Default::default()).collect())
    }
}

pub fn page(samples: &Samples) -> Div {
    let windows = ALL.iter().zip(&samples.0);
    div()
        .flex()
        .flex_wrap()
        .gap(u(24.))
        .children(windows.map(|(moment, (scroll, list))| {
            div()
                .id(moment.0)
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(caption(moment.0))
                .child(
                    div()
                        .w(u(WINDOW.0))
                        .h(u(WINDOW.1))
                        .rounded(px(16.))
                        .overflow_hidden()
                        .child(window(*moment, scroll, list)),
                )
        }))
}
