# P1a.10: The quick access panel

Control-Option-Command-P opens a panel over whatever app is in front, without making FerrisPass the active app. It searches the open vault, says in its footer what Return does, runs that action, copies through the clipboard service, and gives the keyboard back to the app behind it when it closes. While the vaults are locked, what you type waits under secure input for Touch ID. It opens over every state of the app, the hidden one included, shows the selected entry next to the list, and lists its commands in a menu.

The open and the locked panel came with [PR #31](https://github.com/elias-tilegant/ferrispass/pull/31), merged as `19d13f4`; the rest with [PR #44](https://github.com/elias-tilegant/ferrispass/pull/44):

| Commit | What |
|---|---|
| `478abda` | The panel over a hidden app, `src/platform/activation.rs` |
| `b964014` | One rule for a short SAP client, for the launch, the rows, the search and the footer |
| `ccc8a07` | The preview, a search without a match, the error line, a sign-in SAP GUI refuses |
| `d884e28` | The footer's menu |
| `4722b0c` | The main window back with the app after the panel closed over a hidden FerrisPass |

## Opening and closing

The shortcut, Control-Option-Command-P unless switched off in the Auto-Type settings, and Quick Access in the Window menu open the panel. One listener carries both global shortcuts, quick access and Auto-Type, on one `GlobalHotKeyManager` (`src/app/services/hotkeys.rs`). The panel is a `PopUp` window, which macOS makes a non-activating panel: it takes the keyboard while the app the user works in stays in front. It is 680 points wide and at most 460 high, in the upper part of the main display, not movable.

It closes on Escape (the first Escape clears a search that holds text), on Command-W, on the shortcut, on a click into another app, after an action that hands over to another app, and when the vault is locked. Closing removes the window and activates nothing, so the app behind gets its window and its text field back. Command-W and Escape close the panel and nothing else, and Command-M does nothing while the panel is in front: the vault stays open and the main window stays as it was. The handlers that act on a window, Close Window, Minimize, Quit's window geometry and the lifecycle notices, act on the main window and never on the key window. The search and its selection stay for two minutes after the panel closes, in the model (`src/ui/vm/panel.rs`); the window is built anew each time. That a row was picked does not stay: from an empty search a production system has to be picked again, and the preview opens again with the next pick.

## Over every state of the app

A hidden FerrisPass, hidden from the Dock or with Command-W, stays hidden while the panel is open and after it closes. By default macOS unhides an app when one of its windows is shown, and the main window would come back behind the panel. A window whose `canHide` is off is exempt. So GPUI makes the panel off the screen with `show: false`, and `show_panel` in `src/platform/activation.rs` turns `canHide` off on it before GPUI shows it. FerrisPass orders no window in or out for this and never unhides itself.

A click in the Dock or Command-Tab brings FerrisPass back with its main window, as for any hidden app. So do Command-O, "Switch in main window", New and Settings in the panel, Return on an entry with nothing to open or copy, and Command-L when an unsaved entry or a running save holds the lock back, which activate the app. All AppKit calls in `activation.rs` run on the main thread through safe objc2-app-kit methods. The file forbids `unsafe`. If macOS has not made a new panel the key window after a second, the panel closes: it could not hear Escape or lose the keyboard, and hiding the app would not take it away. The wait pauses while the Touch ID dialog is up and starts again with its answer.

## Search and the rows

Typing ranks the open vault the way the main window's search does, at most nine rows, one for each of Command-1 to Command-9. An empty search lists favorites, then recently used entries, then the rest by title. A new query selects the first row; Up, Down and Command-1 to Command-9 pick one and scroll it into view. While Return waits for a production system to be picked, the first Down picks that very row and the next one moves on. The search field is labelled "Search in" and the vault's name. Each row is named after its entry: the kind and the title, the role in words ("Production system", never the letters on the chip), the client, the user and the vault. A row that stands for the same system as others (the same SID and client) has the count in the footer. When their titles differ, as for two customers, the footer names the selected title as well: "Sign in to P01 100 Lindenau as N.WEISS". It compares only what the rows show. The vault's name comes from its file and is cleaned of control characters and direction marks. The panel shows an entry without its notes and its protected custom fields.

An SAP client in `SAP_CLIENT` shorter than three digits reads as the launch writes it: 1 is 001, in the row, in the exact identifier "NHP 001", for the twins count and in the footer.

## What Return does

Return runs the selected entry's main action, which follows from what the entry has. An SAP system with a host, an instance and a password signs in through SAP GUI, and a web login with an http or https address opens its website. Any other entry copies its password, and one without a password is shown in FerrisPass. `registry::primary_command` decides this for Return, the footer and the menu. Signing in, opening a website and showing the entry close the panel; a copy keeps it open. From an empty search neither Return nor a copy acts on a production system the user has not picked with Down or Command-1 to Command-9; the footer says so in ochre instead. The rule comes before the main action, so an SAP system that would only copy its password waits too. Signing in and copying a password wait until the selected row has been fully in view for 300 ms and no vault is still being unlocked. Opening a website or showing the entry, which touch no secret, count for results that have been on screen that long, and one exact match in a vault that was open before the search opens at once unless it is a production system. Command-O closes the panel and shows the entry in the main window.

When SAP GUI cannot be started for the entry, the panel stays open and says so in the error line; a password SAP GUI's launch file cannot carry, with `&`, `=` or a line break, gets a sentence of its own that says to copy it instead and does not name the character. The entry then does not count as used.

## Copies

Command-C copies the user name, Shift-Command-C the password, Option-Command-C the one-time code and Shift-Command-L the address. With text selected in the search field, Command-C copies that text instead, as in any field; the other keys do not change. Which of them wait, and for what, is in [p1a-32-copy-shortcuts.md](p1a-32-copy-shortcuts.md). Every copy of a value, from a key, the preview or the menu, goes through `ClipboardService::write_secret` with the clear time from the settings; the panel has no other way to the pasteboard than this and the field's own copy of selected text, and Cut in the search field writes nothing. A copy keeps the panel open, the entry's row and the copied value change color for 120 ms, the footer says what was copied, a copper line under the search field shows the time until the copy is cleared (a click on it clears the copy at once), and a copied password or user name counts as using the entry. Every action acts on the entry the panel selected, by its id, never on the main window's selection.

## The preview

Once something is typed, or a row is picked, the selected entry shows next to the list: its title, the user name on one line, shortened in the middle to the width it has, the password as twelve dots in a secret field, and the one-time code as "••• •••" in its ring, each under its name and the key that copies it, with a copy button at the end of its line. The seconds next to the ring turn ochre with it in the last five. The panel never reveals the password and never unmasks the code; it has no button for that. The ring is drawn again ten times a second while it shows, and not at all otherwise. The password and the code are read by the selected entry's id while the panel draws and kept nowhere.

Whether VoiceOver runs is read from macOS when the panel opens and each time it becomes key, and passed to the secret field and the ring as it is. Both put their secret into the accessibility tree only while it is shown and VoiceOver runs, which in the panel is never, so no app that reads the tree through accessibility access gets the password or the code.

## No match, the error line and the menu

A search without a match says "No match in" and the vault's name, with a New button and Command-N, which close the panel and start a new entry in the main window. "Switch in main window", which opens the main window, shows while another vault is unlocked besides the open one. Sentence and buttons stand right under the search. A vault without an entry says that nothing is saved in it yet, with the same New button.

What failed, a website that did not open, a value that could not be copied or SAP GUI that did not start, stands in one carmine line above the search, an alert, until the next key. Its text is a fixed sentence and names no entry, user or host. For a copy it says which value it was about, the password, the user name, the one-time code or the address, and whether the entry has none or it could not be copied. The footer confirms copies at the end of its first line, with a tick, and its rule stays in place whatever it says. A copy that does not happen says so in the same place, "Nothing copied. Press again.", in the color of the text and with another glyph, and the shortcuts stay where they are. An entry with a one-time code has Option-Command-C on the second line, unless a sentence stands there. A copy that waits for the next one-time code says so on that line. A failure takes an earlier confirmation away, and a confirmation an earlier failure.

The menu button at the end of the footer opens a popover with the commands the command table offers in the panel and that apply now, each with its keys and its word from the table: the entry's main action, its copies, the address, Show in FerrisPass, Lock everything, Settings and Close. Signing in and opening the website have no keys of their own and show Return's. Open address is left out where Open website already stands. The keys work without the menu too: Shift-Command-L, Option-Return, Command-L and Command-comma, the last one in the locked panel as well. Locking closes the panel, and when an unsaved entry holds the lock back, the main window comes forward with it. While a production system waits to be picked, signing in, opening the website and the copies of its password, user name and one-time code are not in it; locked, only Settings and Close are. A click runs the command under the same rules as its key. Escape closes the menu first, and the search field keeps the keyboard.

## Locked

While no vault is open, the panel is the locked panel. With Touch ID set up, what you type goes into a buffer and shows as dots, in a field with the place and the size of the search in the open panel, and the footer says "Search waiting". Secure input is on from the moment the locked panel is the key window, before the first key, and never while another app is still in front; it is off only while the Touch ID dialog has the keyboard. While the dialog is up, characters, Backspace and Escape that reach the panel are dropped: without a Touch ID sensor in reach the dialog asks for the Mac password, and macOS can leave the keyboard with the panel until you click the dialog. Touch ID starts only from Return or a click on "Unlock with Touch ID", never on its own. After the answer the panel makes itself key again before it takes the next Return. Once the vault is open, what was typed becomes the search, unless 30 seconds have passed since its first key or it is several words without a match, which looks like a password typed into the wrong window. The buffer is wiped after 30 seconds, on Escape, on a click elsewhere and when the panel closes, and never lands in the recently used entries. The locked panel shows nothing from a vault. Without a sensor in reach the button says "Unlock with Mac password". Where only the main window helps, before Touch ID is set up, when there is no vault yet or the vault's file is gone, there is no field, and the button that opens the main window is on Return too. Return waits there while the header of a vault with Touch ID is still being read, since Touch ID may follow. When the field goes away under typed text, the text and secure input go with it. While the panel still offers Touch ID, a failed unlock is said until the text changes, a cancelled one is not. Typed text that ran out after 30 seconds is named, and so is text that did not become the search once the vault opened. The unlock screen's own automatic prompt waits while the panel's attempt runs.

## Deviations

- An empty search shows favorites, recently used entries and the rest as one list, without headers between them.
- The footer's menu has no filter and no way into the actions of a single entry; it lists the commands.
- The rule that drops several words without a match runs when the typed text is handed to the search, after Touch ID, since the locked panel searches nothing before.
- The preview sets no `sharingType`; whether that keeps a window out of screen recordings is still to be tried.
- The panel's window is found among the windows `NSApplication` lists, by its class `GPUIPanel`, not through GPUI's window handle, which needs `unsafe` to read. The panel is the only `PopUp` window of the app. Check both when adding another one or changing GPUI versions.
- What failed moved from the footer's second line to the error line above the search.
- "Switch in main window", in a search without a match, opens the main window, where other vaults are switched to; it unlocks nothing itself.

## What the tests show

The panel's tests open the main window over a test vault the way the app does and then the panel as a second window, and drive it through its keys, actions and clicks (`src/ui/windows/panel/tests.rs`, `tests/apps.rs` next to it, `locked/tests.rs`). They read the accessibility node of each row, each part of the secret field, the ring, the preview's copy buttons, the footer and the search group, and the copies a fake pasteboard got. They show the rankings and the production rule, Return's gate, every copy going through the clipboard service with its clear time and the main window's selection staying untouched, the window handlers acting on the main window only, the two minutes, the ids `fp.panel.row.0` to `fp.panel.row.8` with no title, user or host in them, the model's `Debug` output naming no entry, and the notes and protected fields staying out.

The test platform cannot hide an app. The tests hold what keeps a hidden app hidden: the panel is made off the screen and shown once per opening through `activation`, the native code turns `canHide` off before it shows the window, each way of closing leaves only the main window, and no code outside tests unhides the app, orders a window in or out or changes its opacity. For the preview, the secret "sp-pw-7Qx" and the current one-time code, as they are, in threes and in pairs, are in neither the title nor the user line, and in no node of the secret field, the ring or the two copy buttons, with and without VoiceOver. The copy buttons are read as the design system hands them to GPUI: each is a button named for what it copies, and the texts of its node and the whole node are read. In the source, the panel builds two copy buttons, both in `preview`, each with a literal id and a name from `tr!`, and no function or `impl` block in the panel's files whose signature names the button or a type there that holds it has a description, an accessibility id, a tooltip or an `aria_` property in its body; the flags the panel hands the secret field and the ring follow the VoiceOver answer at opening and on becoming key, never reveal and never unmask; and a click on the password copies the panel's entry, not the main window's.

For the locked panel, a fake of secure input and an in-memory Touch ID store show secure input from the first key moment and never while the panel is open but not key, its release while the dialog is key and its return after, the buffer wiped on every path and replaced while the panel stays key and locked, Touch ID only from Return and the button, and the typed text reaching the search only after the vault opened.

Source scans hold what a runtime test cannot reach: no `cx.activate`, and `show_main_window` only in `show_in_app`, which Command-O and the commands that need the main window use, no pasteboard call but `write_secret`, no log line, one alert and no other live region, no handler reading the key window, no `unhideWithoutActivation`, `orderOut` or `orderFront` anywhere and `setCanHide` only in `activation.rs`, no `.revealed(` and no `.masked(false)` in `view.rs`, the copy buttons' source as just described, besides their read at run time, and every menu row the command table's pair. `tests/architecture.rs` lists every call of `activity::touch`, `confirm` and `unlock_from_panel` with its function.

The characterization tests are unchanged and pass.

## What was checked on a Mac

The open and the locked panel were tried with a preview build before they were merged; the list is in PR #31. Without VoiceOver, Control-Option-Command-P opened the panel; with VoiceOver running it did not (Limits). The checks for the hidden app, the preview, a search without a match, the error line and the menu, and the 50 alternating presses of both shortcuts, are listed in PR #44 for a run by hand with the preview build.

## The security contract

The [contract](../../SECURITY.md#security-contract) was updated after the panel merged. The clipboard tests follow a copy from each part of the panel to the service. The privacy tests distinguish the words an assistive app reads on a row from the ID it uses to find that row.

| Rule | Tests |
|---|---|
| Keyboard and search field | `the_keys_in_the_menu_work_in_the_panel`, `copies_go_through_the_clipboard_service_and_keep_the_panel_open`, `return_runs_the_main_action_of_the_kind`, `the_search_fields_own_copy_and_cut_go_by_the_panels_rules`, `arrow_keys_and_cmd_c_reach_the_panel_while_the_search_field_is_focused` |
| Preview and footer menu | `preview_copies_go_through_the_service_and_keep_the_panel_open`, `the_preview_reads_the_entry_of_the_hit_not_the_main_selection`, `a_click_on_the_value_or_the_copy_button_runs_the_handler`, `the_more_menu_lists_the_panel_commands_enabled_for_the_selection`, `panel_more_lists_every_panel_command`, `menu_open_is_set_while_the_popover_shows` |
| Single clipboard path and timer | `the_panel_never_touches_the_pasteboard`, `the_secret_field_never_touches_the_clipboard`, `a_copy_is_cleared_after_the_time_the_settings_give` |
| Logs and result row IDs | `nothing_in_the_panel_logs_a_title`, `the_locked_panel_never_logs`, `the_panel_model_debug_names_no_entry`, `panel_ids_carry_no_title_user_or_host`, `a_row_is_named_after_the_pattern_and_never_by_the_letters_prd`, `an_accessibility_id_takes_literal_names_only` |
| Website and SAP errors | `a_failed_website_shows_a_carmine_line_without_the_title`, `a_refused_sign_in_shows_a_carmine_line_and_keeps_the_panel_open` |
| Preview and locked input | `the_preview_shows_the_user_and_hides_the_secret_and_the_code`, `the_preview_passes_the_flags_the_field_and_the_ring_need`, `only_build_names_what_the_locked_panel_draws`, `typed_keys_show_as_dots_and_never_as_a_value`, `only_the_dots_show_how_much_was_typed` |

The footer offers Copy password, Copy user name, Copy code and Copy address when the selected entry has those values. The menu test clicks Copy user name. The row and clipboard tests would miss a different row copying the wrong value through the same service.

The log scans cover the panel and view model sources. They can miss direct writes to stderr and calls in helpers outside those folders. The website error test uses an entry without a user name. The preview scan follows the rendered fields from the call to `preview` and cannot catch a second use of the values before that call.

## Limits

- The test platform knows no window kinds, never activates an app, cannot hide one and makes a window key only when a test asks it to. That the panel is a non-activating panel over another app, that the app behind keeps the front and gets the keyboard back, that macOS takes both shortcuts on one manager, and that the main window stays off the screen over a hidden app need a run on a Mac.
- Earlier versions unhid the app, ordered the main window out and hid the app again after the panel closed. On a Mac the window came back behind the panel or flashed when the panel closed, and each fix left another order of events open. That code is gone.
- An isolated run on macOS 27.2 with empty GPUI windows and `show_panel` itself passed all 18 checks: over the hidden app the panel was visible and key while the app stayed hidden and the main window off the screen, three times in a row and when closed and reopened at once; the main window came back on request; and a visible or minimized main window was left alone. Hiding the app while the panel was open left the panel on the screen but took the keyboard from it, which closes it in the app; the run with empty windows could not show that. It did not cover the menu bar item, full-screen Spaces, Stage Manager or VoiceOver.
- With the app on macOS 27.2, over a hidden FerrisPass: the panel opened and closed without the main window, also over a full-screen app, and the Dock, Command-Tab, the panel's menu and Settings in the menu bar menu brought it back.
- After Settings in the menu bar menu, macOS went on listing FerrisPass as hidden while its main window was in front. The cause was the menu bar item, not the panel: see `p1a-11-menu-bar-item.md`.
- Without a Touch ID sensor in reach, the dialog for the Mac password opened from the panel does not have the keyboard until you click it. FerrisPass is not the active app then.
- Repeat on a Mac with the app: the main window stays out of sight while the panel opens and closes, and a Dock click, Command-Tab and Command-O each bring it back. Try it over a full-screen app too.
- `activation.rs` uses objc2-app-kit's `NSApplication` and `NSWindow`, whose features GPUI and the GPUI Kit turn on for their own use of the crate; `Cargo.toml` lists only the features FerrisPass used before.
- VoiceOver is not part of this step. The tests keep secrets and codes out of the accessibility tree, which apps with accessibility access read too (the preview's copy buttons as well, see below), but nothing here is tuned for VoiceOver. With VoiceOver running, Control-Option-Command-P and Control-Option-Command-V very likely never reach FerrisPass, since Control-Option is the VoiceOver modifier; whoever needs both can set the VoiceOver modifier to Caps Lock in the VoiceOver settings.
- `global-hotkey` keeps its event sender private, so the tests put events on a per-thread stand-in; the drain of the real channel is not exercised by a test.
- The panel opens on the main display, not on the display with the pointer, and is 460 points high whatever it shows.
- Vaults carry no kind yet, so the rows and the preview show no badge; rows name no customer other than in the title. A click on a row does not select it.
- While the panel is open, the Auto-Type shortcut does nothing, and nothing says why.
- The footer names the title of one of two like systems only when it can name the user, that is when signing in uses the client and the user the row shows. Otherwise it says "Sign in" and the count.
- A website fails in the panel only when its address is refused: GPUI's `open_url` reports nothing back. Every launch error but a refused password gives the same sentence.
- The menu's row for a main action with keys of its own, such as Copy password, shows those keys and not Return's.
- Copying or opening the address and showing the entry in the app touch no secret, so neither the rule for production systems nor the time in view holds them back.
- The ring gets the time left in whole seconds, so it moves once a second. The one-time code comes from the state as a plain `String`, which is not overwritten when dropped; the panel moves it into a `Zeroizing` string at once.
- The flags test sees what the panel hands the secret field and the ring, not what they keep; a fixed value at the call is caught by the same test's source part.
- The preview's two copy buttons are read at run time as `preview` builds them, through a test-only way the design system opens to its buttons (`IconButton::into_base`). What happens to them after `preview`, on their way to the window, only the source scan holds: in `src/ui/windows` and `src/ui/vm`, where they are built, every function and `impl` block whose signature names the button, a name it is brought in under or a type there that holds it, and `render_open`, which hands the parts on unchanged. A macro, or a function, trait implementation or alias outside those two folders, that changes the buttons after `preview` gets past both.
- The test platform never shows a Touch ID dialog and never moves the keyboard on its own; the tests let another window take key status in the dialog's place. That macOS gives the panel key status back after the dialog and that `ioreg` shows the secure input PID while the locked panel is key need a run on a Mac.
- The panel keeps its own copies of the search's rule for an exact match and of the launcher's rule for the user it signs in as; `names_exactly_as_the_search_does` compares the first over a set of entries, nothing compares the second.
- The locked panel's field takes printable characters and Backspace, nothing else. When macOS refuses secure input, the panel says it needs the main window until it is opened again.
- Opening the panel on the welcome screen puts the most recent vault on the unlock screen, which stays there when the panel closes without unlocking; no test holds that.
- The source scans read text: a call made through a macro, a function in another file or a name brought in under another name gets past them.

## Mutation probes

Each rule was checked by taking it out on a clean tree and running the tests named; the changed lines and the red output are in PR #31 for the open and locked panel and in PR #44 for the rest. The table shows the state of those two; the copy keys have moved since, and the probes for them are in [p1a-32-copy-shortcuts.md](p1a-32-copy-shortcuts.md). Every probe turned its tests red, except where the table says otherwise.

| # | Test | What the probe changes |
|---|---|---|
| 1 | `drain_pressed_hands_both_shortcuts_on` | `drain_pressed` hands on only the first press (`.take(1)`) |
| 2 | `cmd_w_and_escape_close_only_the_panel`, `no_handler_reads_the_active_window` | `close_main_window` takes `cx.active_window()` instead of the main window |
| 3 | `cmd_w_and_escape_close_only_the_panel` | `ClosePanel` calls `request_window_close` instead of closing the panel |
| 4 | `copies_go_through_the_clipboard_service_and_keep_the_panel_open`, `the_panel_never_touches_the_pasteboard` | the copy writes with `cx.write_to_clipboard` instead of `write_secret` |
| 5 | `a_row_is_named_after_the_pattern_and_never_by_the_letters_prd` | the role word taken from the chip's letters |
| 6 | `an_empty_search_never_lets_return_act_on_a_production_system` | the footer names a command for Return while it waits for a production system to be picked |
| 7 | `the_quick_access_hotkey_counts_as_activity`, `activity_is_touched_only_where_listed` | `activity::touch(Hotkey)` removed from the loop |
| 7 | `keys_and_clicks_in_the_panel_count_as_activity` | `activity::touch(Panel)` removed from the panel's key interceptor |
| 8 | `an_accessibility_id_takes_literal_names_only`, `panel_ids_carry_no_title_user_or_host` | the row's id built from the row's name, leaked to a `&'static str` |
| 8 | `raw_accessibility_ids_are_applied_in_one_file` | GPUI's `accessibility_id` with a text, on the locked panel's sentence |
| 9 | `search_and_selection_are_forgotten_after_two_minutes` | `MEMORY` ten minutes |
| 10 | `the_panel_never_activates_the_app` | `cx.activate(true)` when the panel opens |
| 11 | `only_http_and_https_open` | `web_url` lets any other address through |
| 12 | `one_manager_carries_both_registrations` | `HotkeyRegistry::register` makes a new manager for each shortcut |
| 13 | `arrow_keys_and_cmd_c_reach_the_panel_while_the_search_field_is_focused` | Up, Down, Cmd+C and Cmd+1 to Cmd+9 bound in `Panel` instead of `Panel > Input` (stays green: a single-line Kit field has no handler for Up and Down, and its own Copy is caught at the panel's root) |
| 13b | same | 13, and the root no longer catches the field's Copy |
| 14 | `panel_actions_use_the_panel_selection_not_the_main_windows` | Cmd+C copies through `copy_selected_value(Password)`, the main window's selection |
| 15 | `an_empty_search_lists_favourites_then_recent_then_the_rest` | the empty search ranked through `rank` |
| 15 | same | a favorite used recently listed among the recent as well |
| 16 | `quit_and_notifications_from_the_panel_go_to_the_main_window`, `no_handler_reads_the_active_window` | Quit stores the geometry of `cx.active_window()` |
| 17 | `the_search_field_never_writes_its_text_to_the_pasteboard`, now `the_search_fields_own_copy_and_cut_go_by_the_panels_rules` | the root no longer catches the field's Cut |
| 18 | `the_panel_model_debug_names_no_entry` | the model's `Debug` prints the query |
| 19 | `copies_go_through_the_clipboard_service_and_keep_the_panel_open`, `a_copy_is_cleared_after_the_time_the_settings_give` | the panel copies with no clear time (`None`) |
| 20 | `what_the_panel_says_stays_in_its_footer`, `the_panel_builds_no_notification_and_no_live_region` | a refused website also puts up a notification in the panel |
| 21 | `the_panel_builds_no_notification_and_no_live_region` | the locked panel's sentence gets an id and `Role::Status` |
| 22 | `the_auto_type_hotkey_types_nothing_while_the_panel_is_open` | the loop no longer holds Auto-Type back while the panel is open |
| 23 | `rows_for_the_same_system_are_counted_in_the_footer` | the footer counts twins only above nine, which never happens |
| 24 | `reconcile_registers_only_what_the_settings_ask_for`, `one_manager_carries_both_registrations` | `HotkeyLoop::unregister` keeps the id |
| 25 | `an_empty_search_never_lets_return_act_on_a_production_system` | Return runs `registry::primary_command` directly and skips the footer's rule |
| 26 | `keys_and_clicks_in_the_panel_count_as_activity` | `activity::touch` removed from the mouse-down listener |
| 27 | `the_selected_row_carries_the_footer_text_and_the_empty_group_carries_it_too` | every row carries the footer sentence as its description |
| 28 | `locking_closes_the_panel_and_empties_the_model` | locking no longer forgets the search |
| 29 | `clicking_elsewhere_closes_the_panel` | the panel stays open when it loses the keyboard |
| 30 | `the_panel_model_debug_names_no_entry` | `Hit`'s `Debug` prints the kind |
| 31 | `the_panel_opens_as_a_popup_that_takes_focus` | the window is `WindowKind::Normal` |
| 32 | `quit_and_notifications_from_the_panel_go_to_the_main_window`, `no_handler_reads_the_active_window` | the lifecycle notice goes to `cx.active_window()` |
| 33 | `a_copy_is_cleared_after_the_time_the_settings_give` | the clear time taken from `AppSettings::default()` instead of the saved settings |
| 34 | `what_the_panel_says_stays_in_its_footer` | a helper in `src/app/actions.rs`, outside the folders the scan reads, puts up a notification in the main window after a copy |
| 35 | `return_and_the_button_are_the_only_ways_to_touch_id`, `touch_id_starts_only_where_listed` | the activation observer asks `confirm(PanelTrigger::ReturnKey)` and starts the unlock |
| 36 | same | the activation observer asks `confirm(PanelTrigger::Activated)` and starts the unlock with what it gets |
| 37 | `the_tick_calls_expire_if_due` | the tick no longer calls `expire_if_due` |
| 38 | `activation_takes_secure_input_once_before_the_first_key` | the buffer begins with the first key instead of when the panel becomes key |
| 39 | `an_open_but_inactive_locked_panel_holds_no_secure_input` | `PanelView::new` begins the buffer, and `ensure_buffer` no longer asks `is_window_active` |
| 40 | `a_wiped_buffer_is_replaced_while_the_panel_is_key_and_locked` | the tick wipes an expired buffer and begins no new one |
| 41 | `secure_input_is_released_while_the_dialog_is_key_and_taken_again_after` | losing key status to the dialog no longer lets go of secure input |
| 42 | `the_typed_text_becomes_the_search_only_after_opened` | `on_done` hands the text over on `Failed` too |
| 43 | `a_password_like_buffer_never_becomes_the_search` | the `is_password_like` check after `take_query` skipped |
| 44 | `the_panel_regains_key_and_focus_before_it_takes_return` | `take_key` notes the call but no longer calls `activate_window` |
| 45 | `return_waits_while_an_unlock_is_under_way` | Return and the button go for Touch ID while `kind` says `Unlocking` |
| 46 | `return_in_the_open_panel_goes_through_the_gate` | `on_primary` skips `return_accepted` |
| 47 | `the_automatic_prompt_yields_to_a_panel_attempt` | `start_automatic_biometric_unlock` no longer asks `unlock_under_way` |
| 48 | `typed_keys_show_as_dots_and_never_as_a_value`, `only_build_names_what_the_locked_panel_draws` | the field gets `aria_value` with its dots in `locked_parts`, on its way to the window |
| 49 | `closing_the_locked_panel_wipes_the_buffer` | neither way of closing wipes the buffer |
| 50 | `the_locked_panel_shows_nothing_from_a_vault` | locking keeps the model's rows (`forget` keeps `results`), and `refresh` keeps them while no vault is open |
| 51 | `the_countdown_types_nothing_when_the_panel_opened_meanwhile` | `perform_auto_type` no longer looks at the panel |
| 52 | `opening_the_panel_cancels_a_running_auto_type` | `panel::open` no longer rotates the Auto-Type context |
| 53 | `the_panel_shows_no_notes_and_no_protected_fields`, then named `the_panel_reads_no_notes_and_no_protected_fields` | `shown_fields` keeps the protected custom fields |
| 54 | `a_switched_off_shortcut_does_nothing_with_its_old_id` | the loop takes the quick access id from `QUICK_ACCESS_HOTKEY` instead of from what is registered |
| 55 | `close_window_and_quit_reach_the_main_window_from_inside_it` | Close Window and Quit run at once again, not deferred |
| 56 | `minimize_reaches_the_main_window_from_inside_it` | Minimize runs at once again |
| 57 | `a_click_outside_while_the_vault_opens_wipes_and_closes` | losing key status keeps the panel whenever `kind` says `Unlocking`, not only while its own prompt is up |
| 58 | `the_panel_key_again_during_the_prompt_takes_secure_input_back` | becoming key again no longer takes secure input back |
| 59 | `a_wiped_buffer_is_replaced_while_the_panel_is_key_and_locked` | no buffer begins while `kind` says `Unlocking` |
| 60 | `names_exactly_as_the_search_does` | the panel's copy of the rule takes any word after the client as a role |
| 61 | `a_key_calls_expire_if_due` | the key handler no longer calls `expire_if_due` |
| 62 | `a_vault_opened_another_way_gets_nothing_of_what_was_typed` | `locked_state_changed` no longer wipes the buffer when the vault opens |
| 63 | `only_build_names_what_the_locked_panel_draws` | `assemble` gives the body an id, `Role::Group` and a name |
| 64 | `typed_keys_show_as_dots_and_never_as_a_value`, `only_the_dots_show_how_much_was_typed` | `build` draws the dots as a text with an id (`Text::new`), so they get a node of their own |
| 65 | `only_the_dots_show_how_much_was_typed` | `build` gives the unlock button the dots as its description |
| 66 | `an_interrupted_prompt_is_not_asked_again_from_the_panel`, `return_and_the_button_are_the_only_ways_to_touch_id`, `the_typed_text_becomes_the_search_only_after_opened` | `on_done` calls `on_return` after `Answer::Interrupted` |
| 67 | none: `cargo check --locked --all-targets` | `on_activation` calls `start_unlock` with a token it makes itself, `Confirmed(())` (does not compile: the token's constructor is private) |
| 68 | `a_production_role_in_a_protected_field_counts_in_the_panel`, `a_production_system_the_panel_shows_as_a_web_login_waits_too` | `Hit::new` works out whether the entry is a production system from the shown fields only |
| 69 | `the_footer_names_client_and_user_only_as_signing_in_uses_them`, `the_panel_shows_no_notes_and_no_protected_fields` | the footer names the client and the user without comparing them with what signing in uses |
| 70 | `a_combo_auto_type_lets_go_of_goes_to_quick_access_in_the_same_save` | `reconcile` registers without letting go of changed shortcuts first |
| 71 | `the_header_names_the_vault_and_the_footer_mentions_parked_vaults` | the search field labelled `tr!("a11y.search")` instead of with the vault (`view.rs:504`) |
| 72 | `only_build_names_what_the_locked_panel_draws` | `locked_parts` gives the unlock button the dots as its shortcut, which the design system hands to `aria_keyshortcuts` |
| 73 | `a_protected_role_never_takes_production_away_in_the_panel` | `Hit::new` works out whether the entry is a production system from the whole entry only |
| 74 | `the_open_panel_cleans_the_vault_name_as_the_locked_panel_does`, `the_file_name_in_file_missing_is_a_basename_through_display_untrusted` | `turns_direction` without U+061C |
| 75 | `only_build_names_what_the_locked_panel_draws` | `render_locked` builds a `Switch` named after the number of characters typed, `format!("{typed} typed")` |
| 76 | `the_open_panel_cleans_the_vault_name_as_the_locked_panel_does` | `turns_direction` without U+2067 |
| 79 | `the_preview_passes_the_flags_the_field_and_the_ring_need` | the secret field gets `.assistive(true)` (red through the test's source part; the sentinel test stays green, since a field that is not revealed puts nothing into the tree) |
| 80 | `the_preview_shows_the_user_and_hides_the_secret_and_the_code`, `the_preview_passes_the_flags_the_field_and_the_ring_need` | the secret field gets `.revealed(true)` |
| 81 | same | the ring gets `.masked(false)` |
| 82 | `the_preview_reads_the_entry_of_the_hit_not_the_main_selection` | the preview's password copy reads the entry the main window selected |
| 83 | `preview_copies_go_through_the_service_and_keep_the_panel_open`, `the_panel_never_touches_the_pasteboard` | the copy writes with `cx.write_to_clipboard` instead of `write_secret` |
| 84 | `a_failed_website_shows_a_carmine_line_without_the_title` | the sentence for a website that did not open ends in the entry's title and host |
| 85 | `a_short_client_shows_and_ranks_as_the_launch_writes_it`, `the_footer_names_the_client_the_launch_writes`, `one_and_001_are_twins` | `SapSystem::read` takes `SAP_CLIENT` as it is |
| 86 | `a_refused_sign_in_shows_a_carmine_line_and_keeps_the_panel_open` | `sign_in` drops every launch error without a word |
| 89 | `the_ring_ticks_only_while_a_code_is_shown` | the ring's clock runs for any preview, with or without a code |
| 90 | `the_preview_passes_the_flags_the_field_and_the_ring_need` | VoiceOver is asked only when the panel opens, not when it becomes key |
| 91 | `the_carmine_line_clears_on_the_next_key` | the key interceptor no longer takes the line away |
| 92 | `every_menu_row_is_a_shortcut_pair_from_the_command_table`, `no_literals_in_render_code` | a menu row written by hand, its pair from `Shortcut::from_keystroke` and its word as a literal |
| 93 | `the_more_menu_lists_the_panel_commands_enabled_for_the_selection` | the menu lists Return's main action while Return waits for a production system |
| 94 | `menu_open_is_set_while_the_popover_shows` | `render` no longer tells the footer that the menu is open |
| 95 | same | Escape clears the search before it closes the menu |
| 96 | same | the popover takes the keyboard from the search field (no `track_focus`) |
| 97 | `the_preview_shows_the_user_and_hides_the_secret_and_the_code` | the copy button of the one-time code gets the current code as its description |
| 98 | same | the copy button of the one-time code is named with the current code instead of `tr!` |
| 99 | same | `render_open` gives the copy button of the one-time code the current code as its description after `preview` built it |
| 100 | same | a helper in `view.rs`, called from `preview`, gives the copy button of the one-time code the current code as its description |
| 101 | same | the same through a method in an `impl IconButton` block in `view.rs` |
| 102 | same | the same through a helper whose signature names the button only as `CopyButton`, brought in with `IconButton as CopyButton` |
| 103 | same | the same through a helper that takes and returns a struct holding the button |
| 104 | same | the same through a helper in the panel's `mod.rs` |
| 105 | same | the copy button of the one-time code gets the current code as its description (red where the button's node is read, before the source scan) |
| 106 | same | a helper in `src/app/actions.rs`, outside the folders the source scan reads, called from `preview`, gives the copy button of the one-time code the current code as its description |
| 112 | `the_panel_opens_as_a_popup_that_takes_focus`, `every_panel_is_shown_once_and_closing_it_leaves_the_main_window_alone` | GPUI shows the window as it makes it |
| 113 | `every_panel_is_shown_once_and_closing_it_leaves_the_main_window_alone` | `open` never calls `show_panel` |
| 114 | `macos_exempts_the_panel_from_hiding_before_it_shows_it` | the native code shows the window first and turns `canHide` off after |
| 115 | `a_panel_that_never_gets_the_keyboard_closes` | the panel waits for the keyboard without an end |
| 116 | `a_late_close_of_an_old_panel_leaves_the_new_one_open` | closing from inside forgets whichever panel is open |
| 117 | `the_main_window_comes_forward_when_the_panel_closes_for_it` | `show_main_window` activates only the app |
| 118 | `the_panel_waits_for_the_keyboard_again_after_the_dialog` | the wait ignores the Touch ID dialog, or its answer does not start it again |
| 119 | `the_panel_key_again_during_the_prompt_takes_secure_input_back` | keys typed while the dialog is up go into the search |
| 120 | `the_panel_key_again_during_the_prompt_takes_secure_input_back` | Escape while the dialog is up wipes the search or closes the panel |

The agents spent about 18 hours on this, including review and fixes.
