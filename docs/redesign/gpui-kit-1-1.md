# GPUI 0.3.0 and GPUI Kit 1.1

Since December 2026 FerrisPass is built on the official crates of GPUI and on GPUI Kit 1.1. Before, it was `gpui-pre` 0.3.8, a copy of GPUI under another name, with GPUI Kit 0.7.1 (see [p0-01-gpui-kit.md](p0-01-gpui-kit.md)). Where the crates come from and how that is checked is in [release-process.md](../release-process.md#gpui-supply-chain-on-every-gpui-bump), what the redesign needs from GPUI in [gpui-matrix.md](../gpui-matrix.md).

## What the code does differently

- **Opening a window is a task.** `App::open_window` gives the window a few turns later, and dropping the task calls it off. `src/ui/windows/in_turn.rs` runs everything that opens a window one after the other, so whoever asks twice finds the first one. A lock can come in between, so the window for one more vault and the one for a copy open off the screen and are activated after a second look. A test that needs a window at once takes `TestAppContext::add_window`.
- **A key press is parsed for a system**: `Keystroke::parse_with_os(key, OperatingSystem::Mac)`. `KeyBinding::new` does that by itself.
- **One event for every kind of scrolling**: `ScrollEvent` and `on_scroll`.
- An element of our own needs no `impl IntoElement`.

## What the Kit does differently

- **Lines break by the rules of Unicode.** A closing quote, a question mark or one half of ⌘⏎ no longer begins a line. A line can end after a hyphen.
- **The first Tab in a window without a focus goes to the first stop.** Before, the first one did nothing.
- **An input asks for one frame when its caret is at another place** than in the frame before. It tells the input method of macOS and draws nothing. A test that counts frames lets that one pass first.
- **An input of one line drops tabs**, not only line breaks. [Text fields](text-fields.md) says what the app does about it.
- **An input passes Copy, Cut, Undo and Redo on** when it has nothing to do for them. Our fields stop them, see there as well.
- **New keys in every field**: ⌃B and ⌃F move by a letter, ⌃H deletes one and ⌃K deletes to the end of the line, as in other apps of the Mac. ⇧F10 opens a menu of the Kit, and no part of the app has one. The other new keys in `tests/snapshots/keymap.txt` belong to parts of the Kit the app does not use (tables, trees, lists, grids, comparisons, its popovers and dialogs).
- **An input can check the spelling** if it is given something that does. None of ours is, and none may be: it would see every word of a vault.

## At rest

A password manager is open all day, so a window nobody touches must not draw. On macOS 14 and later the display link of GPUI pauses after a frame in which nothing changed. Before, FerrisPass was woken for every picture the display showed.

What still draws, and only in the window in front: Ferris on the lock screen (ten times a second), the ring of a one-time code (ten times), a caret (twice). `at_rest_nothing_is_drawn` holds that an entry without a code draws nothing and asks for no frame.
