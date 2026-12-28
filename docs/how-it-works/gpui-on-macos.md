# GPUI on macOS

FerrisPass draws its windows with GPUI 0.3.0 and GPUI Kit 1.1.0 (the crates `gpui-component` and `gpui-base`). This page is about the places where GPUI and macOS do not work well together, and about testing and building with GPUI.

## What GPUI leaves to us

GPUI makes the windows, the menu bar and the Dock menu. What it cannot do is in `src/platform/`, one file per system API, and the comment at the top of each says why it exists. Some gaps are easy to miss:

- GPUI cannot move a window, tell whether one is in the Dock, or close a save panel it has opened.
- It does not tell an action that its key is being held down and repeats.
- It does not draw a window that nobody can see. macOS keeps the last picture and shows it in Mission Control. After a lock that would be the open vault, so `last_picture.rs` makes GPUI draw a new one. The Dock has a picture of its own, taken when the window went there, and drawing does not change it. `dock_picture.rs` puts another one over it.

Some AppKit calls lead straight back into GPUI: a new window size makes it draw, and a panel tells it that its window is no longer in front. Do not make such a call inside an update of the app, where the `App` is already borrowed and GPUI would borrow it again.

`App::open_window` gives you the window a few turns of the event loop later, and a lock or a second request can come in between. `src/ui/windows/in_turn.rs` opens windows one after the other, so the second request finds the window of the first.

## Panels and activation

Quick Access and the small display after typing are windows of the kind `WindowKind::PopUp`. GPUI makes each an `NSPanel` that does not activate its app and appears on every Space and over full-screen apps. The other app stays in front, and gets the keyboard back when the panel closes.

While FerrisPass is hidden, showing a panel would bring back the whole app with its main window, unless `canHide` is off for the panel. So both panels are created with `show: false`, get `canHide` turned off, and are shown after that.

A panel made with `focus: false` still takes the keyboard when it is clicked. `setBecomesKeyOnlyIfNeeded(true)` stops that, and its buttons keep working. Do not swap the class of the window instead: GPUI panicked when it freed such a window, and the app quit.

`cx.activate(true)` brings FerrisPass to the front, but picks no window and brings none back from the Dock. `window.activate_window()` does that, but does not bring the app to the front. To show the main window you need both.

## Menus while a panel is in front

GPUI asks the window in front which menu items are available, and does not count a panel as one. While a panel is in front, only items the app itself listens for (`cx.on_action`) are available, and the rest are gray. That is why "Lock Everything" has such a listener.

Such a listener runs while the window that sent the action is still being updated, and cannot update that window. Use `cx.defer`.

Give an action one shortcut only: with two, the menu bar shows the first and a context menu the last. Do not bind ⌘[ or the like, which a German keyboard cannot type, nor Option with only a letter or digit: ⌥L is @ there.

## Touch ID over a panel

The Touch ID dialog appears above a panel and takes the keyboard. The panel does not get it back automatically, and Return would go to the app behind it. Quick Access calls `activate_window` as soon as the dialog is gone.

macOS reports `SystemCancel` when the dialog loses the focus, and also when the lid is closed and the sensor is out of reach. Ask `canEvaluatePolicy` first to tell them apart.

## Secure event input

While secure event input is on, other programs cannot read the keys. macOS counts the calls for the whole login session: each one that turns it on needs one that turns it off, or other programs stay blocked. `secure_input.rs` returns a guard for that, and also turns it off when FerrisPass locks, quits or panics.

Turn it on once the window has the keyboard, not when it opens: another app may still have it then. Global shortcuts still work.

## Asking other apps

Auto-Type reads the title of the window in front through the Accessibility API. The other app answers when it gets to it, and macOS waits six seconds unless you set a timeout. A timeout applies to one element and not to those it returns, so set it before each call.

The app in front does not always have the keyboard: Spotlight and Quick Access take it while another app stays in front. Ask the system for the focused app before you type.

## The address in a browser

FerrisPass does not read the address a browser shows, and its shortcut for typing picks no entry in a browser ([the security contract](../security-contract.md#typing-in-and-window-titles) says why). If you want to add it, start from what we measured on macOS 27:

- Safari has the address as `AXURL` on the web area, and in its address field.
- Chromium has no web area until something turns on accessibility for its pages, but its address field can be read.
- LibreWolf, which uses the engine of Firefox, had neither.

Safari took up to 395 ms to answer while a page was changing, Chromium less than 43 ms. We have not tried Chrome, Edge, Arc or Firefox.

## Files from the Finder

macOS can hand over a file before the app has finished launching, and GPUI drops what arrives while nobody listens. So `on_open_urls` is set before `run`.

`Info.plist` lists `.kdbx` with the rank `Alternate`, so that vaults stay with the app you have chosen for them. FerrisPass has no URL scheme. A link would arrive in the same place, which ignores everything but files.

## What VoiceOver sees

GPUI tells VoiceOver about an element that has an id and a role. Plain text without an id does not reach VoiceOver, and secrets are drawn that way on purpose. `Text` with an id and the Kit's `Label` pass on their words, so never put a secret into one. [The page about the interface](interface.md#voiceover) says how VoiceOver gets a password that is shown.

- `uniform_list` has no node of its own. Wrap it in an element with a role.
- The roles alert and status are not read out on a Mac. `src/ui/ds/components/announced.rs` makes a line that is.
- When VoiceOver presses an element that only has a click handler, GPUI clicks its middle, which misses if something is on top. Add a listener with `on_aid_action`.
- `aria_keyshortcuts` does not reach VoiceOver.
- GPUI has no way to say that a control is disabled. The controls of `gpui-base` do it with `a11y_disabled`, which works for your own as well.

## Tests without a window

`#[gpui::test]` needs no screen and no Metal. Its text system has no fonts, so it cannot measure text. `tests/text_system.rs` uses the real one.

In unit tests, a `fake` module replaces macOS in the platform modules. A test under `tests/` gets the real one.

Accessibility is off in a test window until you call `simulate_accessibility_activation`. Then `debug_a11y_tree_json` shows what VoiceOver would get.

## Building without a network

The build script of `gpui_platform_apple` runs `cargo metadata` in its own folder to find the source of `gpui`. For that, cargo needs the crates in the `Cargo.lock` that `gpui_platform_apple` ships, and some are not in ours. They are not compiled, but without them the build goes to the network or fails.

`scripts/fetch-crates.sh` downloads the crates of both locks. The shipped lock has a checksum for each crate, and ours has the checksum of the archive the shipped lock comes in. After that, `scripts/without-network.sh` runs a build with all connections refused.

## After an update of GPUI

No compiler error will tell you if one of these changes:

- The class of a panel is called `GPUIPanel` (`activation.rs` looks for it), and its style gives Quick Access round corners.
- GPUI does not count a panel as the window in front.
