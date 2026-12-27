# P1a.07: One idle clock for the auto-lock

The auto-lock now reads one clock for the whole app instead of a timestamp on the main window's view, and only input the user gives FerrisPass moves it. That is any key press, click or scroll in a window, or the pointer moving over it while it is in front. The quick access panel, the global shortcuts, the menu bar item and presses with an accessibility aid got their calls later, with the steps that built them.

Started from `p1a-08-secure-input` at `5031d12` on 2026-11-02.

| Commit | What |
|---|---|
| `d85c0c7` | `src/app/services/activity.rs`, the auto-lock and the window reading it, the list of call sites and the tests |
| `8a7b1cc` | SECURITY.md and this page |
| `506310e` | Shortcuts, clicks, scrolling and the pointer over a dialog count as input in the window |
| `4e21c3f` | This list and the time in the progress log |
| `d92f331` | A test of the clock as the app builds it, with a touch and a reset from a second thread |
| `a303725` | The unit test comments say what a new source needs |
| `2647e9f` | This page and the progress log on the two before it |
| `3436e34` | Every call of `activity::reset` is held to a list of its own |
| the last one | This page on the resets |

## What counts as activity

`ActivitySource` has one name for each kind of input that holds off the auto-lock:

| Source | Input | Called from |
|---|---|---|
| `WindowInput` | a key press, a click or a scroll in a FerrisPass window, or the pointer moving over one while it is in front | `src/ui/windows/input.rs`: a keystroke interceptor for the window and three pointer listeners on it |
| `Panel` | a key press, a click or a scroll in the quick access panel | `src/ui/windows/panel/view.rs`, added later |
| `Hotkey` | the global shortcut for quick access or for Auto-Type, at the moment it is pressed | `handle` in `src/app/services/hotkeys.rs`, added later |
| `StatusItem` | a click on the menu bar item, also the one that opens its menu | `src/app/services/menubar/mod.rs`, added later |
| `Aid` | VoiceOver, Voice Control or another accessibility aid presses, opens or steps something in a window or in the quick access panel | `src/ui/ds/aid.rs`, added later: see below |

Nothing else moves the clock, apart from the baseline the auto-lock task sets when it starts (see below). Background work doesn't: sync, the TOTP tick, favicon downloads, the update check, launch cleanup, and the auto-lock check itself, which only reads it. Nothing from outside the process reaches it either: there is no function that turns an event in another app into a `touch`, and a global shortcut counts when it is pressed, not while it is registered.

The window's input used to be counted by two listeners on its root element, `on_key_down` and `on_mouse_move`, and three kinds of input got past them:

- GPUI hands a key to an element's key listener only if no key binding took it, so Cmd+C, Cmd+F, the arrow keys, Return and Escape never counted. A keystroke interceptor (`count_key_presses`) now sees every key in the window before bindings and text input do.
- A click without moving the pointer, and scrolling, had no listener at all.
- A dialog that blocks the pointer for the view below (`occlude`, as the About box and the entry editor do) hid the root element's listener, so pointer input in it didn't count. The pointer listeners now go on the window itself, registered in the paint of an empty canvas, and see every pointer event in the window.

GPUI also tracks the pointer over a window while another app is in front (`NSTrackingActiveAlways` in its macOS backend), so moving the mouse in another app across a visible FerrisPass window used to count as activity. A move now counts only when `window.is_window_active()`. Clicks and scrolling count either way: macOS sends a scroll to the window under the pointer, so scrolling there is scrolling FerrisPass, and a click brings the window to the front. Key presses only reach the window in front.

An accessibility aid was added after a test on a Mac, where a vault locked after four minutes in which nothing but buttons had been pressed. GPUI calls the listener that an element has for the aid and makes neither a click nor a key press of it, so nothing above saw it. Every such listener is now added with `on_aid_action`, which counts it, and `only_one_place_listens_to_accessibility_aids` in `tests/architecture.rs` turns down GPUI's own `on_a11y_action` anywhere else. An element with a click handler and no such listener gets a click from GPUI, which counted before as well.

## Where the clock is read

Only `src/app/services/lock.rs` reads it. Its idle check runs while a vault is unlocked, or a master password is typed in for one, and the auto-lock is on. When it starts, it calls `activity::reset(now)`, so a vault opened after a long pause is not locked on the first check. That is the only reset in the app: a reset holds off the lock just as input does, so one in background work would keep the vault open for good. Every five seconds it calls `lock_if_overdue`, which asks `activity::idle_for(now)` and `activity::lock_is_due_with`, with the times read from the settings on each tick.

A tick can come late: while a menu is open, the timer waits. So `lock_if_overdue` also runs before a command from the menu of the menu bar item, from the Dock or from "Lock Everything" in the menu of the app, and before a press of a global shortcut counts as input. A vault that is overdue by the clock of the app locks then, and Auto-Type types nothing. A click on the menu bar item and input in a window count first. The clock of the Mac, for whoever has chosen that one, has been moved by the key press itself, so a press in the few seconds before the tick holds that lock off, as any key does.

The clock is wall-clock time (`SystemTime`), as the field was. `Instant` stops while the Mac sleeps, and hours asleep would count as no idle time. A clock that jumps backwards makes `idle_for` return `Duration::MAX`, so the lock is due at once instead of later. Before the first `reset` the clock reads as the epoch, idle for decades, so a task that skipped it would lock rather than never.

The clock is a `static` behind a `Mutex`, written from the main thread in practice. `touch` needs no GPUI context, so a callback from AppKit can call it too. In unit tests each test thread has its own clock: libtest runs tests side by side, and the GPUI test executor runs a test's tasks on its thread, so one test typing into its window can't reset the clock another test is watching. That leaves the `static` out of every unit test, so `tests/idle_clock.rs` builds against the library the way the app does and checks it: a touch and a reset on one thread are read on another, as they would have to be if something moved the clock from a thread of its own. The global shortcuts are handed on by the main thread.

## How the list of call sites is kept

`activity_is_touched_only_where_listed` in `tests/architecture.rs` reads every `.rs` file in the repository, with the tokenizer the `unsafe` check uses, so comments and strings don't count. Test code is left out: items under `#[cfg(test)]`, and the files a `#[cfg(test)] mod name;` pulls in with the modules below them. Everywhere else it finds each call of `activity::touch`, `activity::touch_at` and `activity::reset`, however the path to the module is written, and holds them against two lists:

- `ACTIVITY_CALL_SITES` has the files that may call `touch`, each with the source its calls name.
- `RESET_CALL_SITES` has one line per call of `reset`, with the file and the function the call is in. A closure or a task the function spawns counts as part of it.

It fails, with the file and line where there is one, on:

- a `touch` from a file that is not on its list, or with a source the list doesn't give that file,
- a `reset` in a file and function that has no line left on its list, which includes a second reset in a listed function,
- a line on either list that no call matches any more,
- a `touch` that doesn't name its source as `ActivitySource::<name>`, for example one that passes a variable along,
- `touch` or `reset` imported or used as a value, a glob import from the module, or the module renamed with `as`, since calls through another name would go unseen.

Both lists are in `tests/architecture.rs`, each line with a comment that says what calls there. `tests/idle_clock.rs` is on both: the scan reads the files under `tests/` as well, and that test touches and resets the clock from a second thread. A step that adds a source adds its call and one line to the first list, and the line is what review looks at. A new reset would need a line of its own and a reason for it.

`only_listed_sources_exist` in the module has a `match` over `ActivitySource` without a `_` arm, so a new source does not compile until it has an arm there. The arm does not put it in `ALL_SOURCES`, the list `touch_resets_idle` goes through. That is a second edit, which the comments in the test module ask for and nothing checks: Rust can't go through an enum's variants without naming them.

## Tests

Each rule was checked by taking it out; the changed lines and the failing output are in [PR #20](https://github.com/elias-tilegant/ferrispass/pull/20).

| Test | What it holds |
|---|---|
| `lock_is_due_at_threshold`, `lock_never_due_without_threshold` | the lock is due from the threshold on, and never with the auto-lock off |
| `lock_is_due_when_clock_goes_backwards` | a `now` before the last input reads as `Duration::MAX`, and the lock is due |
| `touch_resets_idle`, `only_listed_sources_exist` | every source moves the clock, and there are no others |
| `reading_the_clock_does_not_reset_it`, `reset_moves_the_baseline_both_ways`, `a_clock_never_set_reads_as_idle` | reads don't move it, `reset` sets it, an unset clock makes the lock due |
| `the_app_has_one_idle_clock_for_every_thread` (`tests/idle_clock.rs`) | the clock as the app builds it: an unset clock makes the lock due, `idle_for` reads what `reset` set, and a touch or a reset on another thread is read on this one |
| `key_press_in_the_window_resets_the_clock`, `shortcut_in_the_window_resets_the_clock` | a typed key and a key an action takes (Cmd+F) both move the clock (headless window) |
| `click_in_the_window_resets_the_clock`, `scrolling_in_the_window_resets_the_clock` | a click without a move, and a scroll, move it |
| `pointer_over_a_dialog_resets_the_clock` | the pointer over the About box, which blocks the pointer for the view below, moves it |
| `background_tick_does_not_reset_the_clock` | 30 seconds of TOTP ticks and auto-lock checks leave it where it was |
| `pointer_counts_only_while_the_window_is_in_front` | the pointer over the window moves it only while the window is active |
| `auto_lock_locks_once_the_clock_passes_the_threshold` | the task reads this clock: three idle minutes keep the vault open, four lock it |
| `auto_lock_starts_counting_when_the_vault_opens` | the task sets the baseline when it starts |
| `the_quick_access_hotkey_counts_as_activity`, `the_auto_type_hotkey_counts_as_activity` | a press of either global shortcut moves it, a release does not |
| `an_overdue_lock_comes_before_a_press` | a press that comes before the idle check does not take back a lock that is overdue |
| `activity_is_touched_only_where_listed` | the lists of call sites for `touch` and `reset` |
| `activity_touches_are_found_with_their_source`, `activity_resets_are_found_with_their_function`, `files_under_a_test_only_module_are_found` | the scan itself, on samples with each finding, and which files it takes for test code |

`automatic_lock_discards_the_draft_and_says_so` and the other characterization tests are unchanged and pass.

## How to check by hand

On a preview build, with the auto-lock at its default of 4 minutes and a vault open:

- Leave the FerrisPass window in front and move the mouse over it now and then, without typing, for five minutes. The vault stays open.
- Work only with the keyboard for five minutes: Cmd+F, the arrow keys through the list, Cmd+C on an entry. The vault stays open.
- Put the FerrisPass window next to another app, click into the other app and work there for five minutes, moving the mouse across the FerrisPass window a few times. The vault locks within five seconds of the four minutes being up.
- Leave the Mac alone with FerrisPass in front for five minutes. The vault locks.
- Turn VoiceOver on, leave the pointer alone and press something with Ctrl+Option+Space once a minute for five minutes. The vault stays open.

## Limits

- A command chosen in the menus of the app with the pointer doesn't count by itself. macOS shows the menu, GPUI hands the command to the window or to the app, and there is no one place where FerrisPass sees all of them. The pointer that comes back to the window counts.
- Text that comes in without a key press doesn't count either: dictation, the emoji picker, and an accessibility aid that sets the text of a field or puts the keyboard there. Those listeners belong to the text field of the component library.
- For whoever has chosen that input "on the Mac" counts, only the clock of the Mac does, and a press with an accessibility aid does not move it. If macOS does not count such a press as input, a vault locks on somebody who works with Voice Control alone. That is a guess. Nobody has tried it on a Mac.
- The scan sees the calls themselves, not who calls the function around them. A function in a listed file that wraps `touch`, or a listed function that wraps `reset`, can be called from anywhere, and code that another crate's macro generates is out of its reach; review of the listed files covers both. Code inside `src/app/services/activity.rs` sets the clock without the module's path and is not on either list; it is the clock.
- `RESET_CALL_SITES` pins a reset to its function, not to its place in it. Moved from the start of `sync_idle_check` into the task's loop, the reset still matches its line; `auto_lock_locks_once_the_clock_passes_the_threshold` and `background_tick_does_not_reset_the_clock` fail then.
- The shell tests build the real `AppShell` and read the real `settings.json`. They set the auto-lock themselves and use a fake pasteboard.
