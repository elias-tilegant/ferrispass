# About FerrisPass

A small window that says which version this is and leads on: to what is new, to a report, to the source code and to the licenses. It opens from the menu of the app while the switch for the new main window is on. The old window keeps its dialog.

| Where | What |
|---|---|
| `src/about/mod.rs` | the addresses, the line for a report, the parts of FerrisPass with their licenses |
| `src/about/libraries.rs` | the list of the libraries in the app |
| `src/about/reflow.rs` | turns a license that was broken into lines by hand into paragraphs |
| `src/ui/vm/about.rs`, `locales/about.yml` | the pages in words, and what each row leads to |
| `src/ui/ds/components/about/` | the parts of the pages |
| `src/ui/windows/about.rs`, `about/sheet.rs` | the window, its keys, and a page put together |
| `src/platform/mac_version.rs` | which macOS this is |
| `scripts/library-list.py`, `scripts/licenses/` | make the list for a release |

## The window

- There is one. Asking again brings it to the front, on the page it is on.
- It says nothing about a vault. So it opens while everything is locked, stays when something locks, and locks nothing when it closes. It lies over no entry that is being written, because it is a window of its own.
- It has one size for each text size and follows the settings. The same part of a page shows with another text size. On a display without the room the window is smaller, and the page scrolls and comes along with the keyboard.
- Its name is in the language of the app, also when that changes while it is open. macOS shows the name in the menu "Window", and AppKit finds the window by it. The settings do the same with theirs (`src/ui/windows/name.rs`), and so do the menus at the top of the screen (`install_app_menus` in `src/app/actions.rs`).
- A page that opens has the keyboard on its title, the first one too, so VoiceOver begins there. "Back" and Escape give it to the row that led there, at the place the page was scrolled to. Escape on the first page closes the window.
- The arrow keys go from row to row, and scroll a license. ⌘C copies the version on the first page and what is selected in a license.
- What has the keyboard is always drawn, because GPUI gives no key to anything else. The list of the libraries draws only the rows that show, so the list has the keyboard and not a row. The next arrow brings the row back that was scrolled away. VoiceOver reads the row, and how many there are.
- "What's new" opens the page about this version in the main window, and this window closes.

## Reports

FerrisPass sends nothing. Both ways open GitHub in the browser, with addresses that are written into the app: a report everybody can read, and a confidential one about a security problem. The page says before the press that it takes an account there and who can read it. "FerrisPass 1.0, macOS 27.2" can be copied, and nothing puts it into an address.

## Licenses

The texts of FerrisPass itself, the two fonts and the icons are in the app. "Software by others" is the list of the Rust libraries that are linked into it. `scripts/build-mac.sh` makes it before the build and puts it into the app, where the signature covers it. An app that was built by hand has no list, and the row is not there.

The script asks cargo which crates a release has: no build scripts, no macros, no tests. It needs `python3`, `cargo` and `rustc`, installs nothing and builds nothing. What cargo takes from a repository is shown with its commit instead of a version.

The texts are the files in each crate. NOTICE, COPYRIGHT, PATENTS and THIRD_PARTY go along and do not count as a license. What a crate says about its license is read as an expression: of "MIT OR Apache-2.0" one text is enough, of "Apache-2.0 AND ISC" both have to be there. The script knows the text of a license by sentences in it. A title is not enough, and no text does for two licenses. A crate from a repository may have its license at the root of that. Where the MIT or the Apache license is still missing, it is added with the names of the authors, and the log of the release says for which crate.

The script fails, and the release with it, for a license without a text or with one it does not know, and for a file that is not text in UTF-8 or Latin-1. It names the crate. `tests/library_list.rs` runs it with every full test run, so that this shows when a library is added and not on the day of a release.

## Left to check on a Mac

- "About FerrisPass" in the menu, with the main window open, hidden and closed.
- VoiceOver: the title first, "Copied" once, "Opens the browser" with each row that does. In "Software by others" the name of the row with the arrow keys, and its number.
- The name of the window in the menu "Window" after another language in the settings.
- Another text size in the settings while the window lies at the edge of a display.
- Both ways to report, up to the page of GitHub, and "Source code".
- A part of the GPL selected over several paragraphs, and copied.
- A release built with `scripts/build-mac.sh --skip-notarize`: "Software by others" is there.
