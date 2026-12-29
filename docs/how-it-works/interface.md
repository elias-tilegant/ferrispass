# Interface

This page is for changing a window or adding one. The state behind the windows is described in [architecture.md](../architecture.md).

## Where things are

Most of the code is in three folders under `src/ui/`.

`vm/` holds the view models. A view model reads the state of the app, decides what a window shows and what its keys do, and draws nothing.

`ds/` is the design system: colors, text styles, glyphs, motion and, in `ds/components/`, the components. A component is given its values, its words and its handlers. It knows no vault, opens nothing and copies nothing. Parts that only one window uses have a folder of their own, such as `ds/components/settings/`.

`windows/` has a module for each window. It opens and closes the window, passes keys and clicks on, and puts the components together. In the larger ones, the comment at the top lists the rules the window follows. Read it first. The root of the main window is in `src/ui/shell/`, its lock screen and dialogs in `src/ui/screens/`.

The commands in menus and Quick Access are in one table, `src/app/registry/`. Most key bindings are in `src/app/actions.rs`; some windows bind their own next to their code.

## Adding a window

`src/ui/windows/about.rs` is a small window to start from. A new one needs a view model, a file with its text in `locales/`, a gallery page for each new component, and the module itself. In the module:

- Open the window through `in_turn`, so that it waits for windows that are still opening. Handle the error of `open_window`: GPUI opens no window while the app quits, and a panic ends a release build.
- Put the view into GPUI Kit's `Root`.
- Call `input::follow` when you make the view and add `input::pointer_activity()` to what it draws. Without them the auto-lock does not notice that you are using the window.
- Give the keys their own key context, and bind them from `actions::init`. `tests/snapshots/keymap.txt` lists all bindings the app sets there. After a change, generate it again with `UPDATE_KEYMAP_SNAPSHOT=1 cargo test --locked --test keymap`.

## Colors

Colors come from `design/tokens.json`, and [design/README.md](../../design/README.md) says how to change one. Code reads them through `cx.ds()`.

There are four modes: light, dark, and each of them with more contrast if "Increase contrast" is on in macOS.

Five colors have a meaning. Copper is for the main action, and a view has only one. Ochre asks for attention, carmine warns of danger, blue marks a decision that is waiting for you, and patina means that something is saved or up to date. The vault colors stand for a vault and nothing else. Never say something with a color alone: add a word or a shape.

## Text

Text is 13 points, or 15 if you choose the large size in the settings. Write heights and spacing as `u(points)`, in points at the standard size, so that they grow with the text. Text takes one of the styles in `src/ui/ds/typography.rs`, as in `.text_style(TextStyle::Body)`. No style is smaller than 11 points.

The typeface is the macOS system font. Passwords, one-time codes, host names and other text where `0` and `O` must not be confused are set in Atkinson Hyperlegible Mono, which is included in the app.

A long name is cut in some places and wrapped in others. If it is cut, a tooltip has the whole text. A password that is shown wraps and never gets a tooltip.

## Words

FerrisPass speaks German or English, whichever comes first in the language settings of the Mac, and English if neither is there. It reads that once, at startup.

All text is in `locales/`, both languages side by side. Only what the app says about its versions is in [`news/`](../../news/README.md). Code reads it with `tr!("key")`, or `tp!` if it depends on a number. Write whole sentences with placeholders and do not join pieces, because the word order differs between the languages. Dates and numbers go through `i18n::fmt`. Add a new file to `CATALOGUES` in `src/i18n/mod.rs`.

`design/glossary.toml` has the words FerrisPass uses and the ones it avoids: a "one-time code" and not "TOTP", for example. The German texts say "du". An error message says what happened, without "Error:" in front and without an exclamation mark.

The response to a click or a key appears where the user made it. Any other notice stays in the window until the user closes it or it is no longer true. No message pops up in a corner and disappears.

## Text fields

Every text field sits inside an element with `keys_of_one_line` or `edit_keys_end_here`, from `ds/components/input_keys.rs`. Otherwise ⌘Z in an empty field would reach the window behind it and bring back a deleted entry. The first also handles pasted line breaks: in ordinary text they become a space, and a password with one is refused with a message. `TextField`, and `SecretInput` for a password, have all of this.

## Keyboard

The focus ring appears only when the focus was moved with the keyboard. On a long page, such as an entry, the control with the ring also scrolls into view.

Return never does something that cannot be undone: a button for a dangerous action cannot be the default button. Escape goes back one step.

A question the user did not bring up accepts no answer for the first 300 ms, because a key pressed just then was meant for something else. A click counts for what was there when the mouse button went down, and a key that is held down acts once.

## VoiceOver

A control needs a name, and most constructors panic without one. A row is one element with one full name. VoiceOver does not mention decoration.

A hidden password reaches neither the component nor VoiceOver: the component draws twelve dots whatever the length. While the password is shown, `SecretField` gives it to VoiceOver as the value of its copy button, and only if VoiceOver is running. The text it draws has no id and does not reach VoiceOver. Accessibility ids consist of fixed names and a number, so no title or host name ends up in one.

A component whose text changes without the user doing anything uses `announced`. Keep countdowns out of it, or VoiceOver reads out every second. Presses by VoiceOver go through `on_aid_action`, which also tells the auto-lock that somebody is there.

## Motion

Take times from `duration` in `src/ui/ds/motion.rs`. It gives 0 after a key press, so that nobody who uses the keyboard has to wait. With "Reduce motion" on in macOS, a change is a short fade at most and nothing moves. Three movements ignore the keyboard rule: the password field on the lock screen shakes when the password is wrong, Ferris shakes his head with it, and a starfish wobbles when you mark your very first favorite. The controls of GPUI Kit have their own animations and ignore it too.

## Ferris

Ferris is the crab on the treasure chest. He is decoration, so everything he shows is also there in words.

He appears in three kinds of places:

- where a page would otherwise be empty, such as the lock screen, a new vault, or a search without a result
- where something went well: in the first start, in "What's new", and on "Security" when there is nothing to do
- beside an error that costs nobody anything: a wrong master password, a file that is not where it was, no connection, an account without access, or an update that did not go through

He is never beside a decision that cannot be undone, a failed save or unsaved changes, a sign-in to a production system, a release that could not be verified, or a security hole. The joke is only ever in the picture. The words beside him say plainly what happened and what to do.

`FERRIS_PLACES` in `tests/architecture.rs` lists every file that may show him, so a new place is a decision and not an accident.

He moves when the pointer or a click sets him off, for 1.2 seconds at most. A key press, a dialog, another window in front or "Reduce motion" ends it with the still picture, and nothing waits for him. Some movements need no pointer on him: he breathes on the lock screen, wakes up when you unlock, falls asleep after a click on a lock button, shakes his head at a wrong master password, and waves once in the first start and in a new vault.

The poses are in `src/ui/ds/components/ferris/poses.rs`. Each is a function of time that begins and ends with the still picture. The scenes are in `moments.rs` beside it.

## The design gallery

```sh
cargo run --example design_gallery
```

The gallery shows every component in all its states, and whole windows with sample data. It opens no vault and reads no settings. Choose a page in the list on the left or with ↑ and ↓. The keys 1 to 4 switch between the four modes, - and + change the text size, L the language and G the background of the main window. While a text field has the focus, the keys type instead.

The gallery runs with "Reduce motion" and VoiceOver off, so check those two in the app. `cargo test` draws every page in all modes, and fails if a component module is on no page.

### Pages as pictures

```sh
cargo run --example design_gallery -- --pictures /tmp/after settings dark
```

This draws the pages without opening a window and saves them in the folder. The words at the end choose the pages and how they are drawn:

- `light`, `dark`, `light-contrast` and `dark-contrast` are the modes, `13` and `15` the text sizes, `en` and `de` the languages. Whatever you leave out is drawn both ways: `dark` alone gives four pictures of a page, in both text sizes and both languages. If you leave out the mode, you get `light` and `dark` but not the two with more contrast.
- Any other word picks the pages that have it in their name. If no page does, you get a list of all of them.

If you say nothing about mode, text size or language, there are two pictures of each page: English in light at 13 points, and German in dark at 15. A tall page is split into several pictures that overlap a little. Everything that moves in the app is shown at rest.

The same code draws the same pictures on the same Mac. If you save them before and after a change, `diff -rq` on the two folders names every page that looks different. Use an empty folder each time, because pictures from an earlier run stay in it.

## What the tests read in the source

Some tests search the source code. They fail on

- text in the app that is not in `locales/`, and text there that has only one language or is not used anywhere
- a word that `design/glossary.toml` says to avoid
- a color written by hand in `ds/` or `windows/`
- an animation outside `ds/`
- a text field without its edit keys
- a call of the Kit's `push_notification`
- an `expect` or `unwrap` on what `open_window` returns

They read the code as text, so a macro or a renamed import can get past them.
