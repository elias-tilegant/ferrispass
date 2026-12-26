# P1a.25, first part: What the menu bar item says

With another app in front, the icon alone shows that a copy FerrisPass made is on the clipboard and how long it stays. The right-click menu says how things are, without naming anything. The item itself, its clicks and its first five commands are described in [p1a-11-menu-bar-item.md](p1a-11-menu-bar-item.md).

Not in this part: starting at login, the Dock badge and the Dock menu, notifications, and the eye and the dot in the icon.

## The level

While a copy is on the clipboard, the raised shell is filled from its underside up. The level has eight steps. They divide the time the settings give: with 10 seconds a step is 1.25 seconds, with a minute 7.5. A step counts until it is over, so a copy with any time left shows at least the last one.

| State | Icon |
|---|---|
| Everything locked | the shell lies flat, with its keyhole |
| Unlocked, no copy | the raised shell with its keyhole |
| A copy that is cleared later | the raised shell, 8 to 1 eighths full, no keyhole |
| A copy that stays ("Never") | the raised shell, full |

The arch of the shell gets narrower toward its top. The steps therefore differ in height and add about the same area each, on a display with 1x as well. With steps of one height, the last one would change only two pixels there enough to notice, and a copy that stays would look like one that has run for a while.

The level takes the place of the keyhole. At 18 points there is no room for both, and without the keyhole even the last step is not mistaken for an unlocked app without a copy. The level turns with the shell, so its surface is parallel to the underside.

`compose` in `src/app/services/menubar/compose.rs` makes the ten images from a `MenubarState` and nothing else. Each is drawn at 18 and 36 pixels the first time it is needed and then kept. They are black with transparency; AppKit gives them the color of the menu bar.

## When it looks and when it draws

`Follower` in `src/app/services/menubar/follow.rs` hears from the clipboard service when a copy is made or cleared. While a copy is there, it looks at the service once a second. A look asks whether the copy is still the newest thing on the clipboard, by the change count alone, and how much time is left. The first look that finds no copy is the last one; after it no timer runs.

macOS does not tell an app that something else was copied. So a copy that stays is looked at once a second too. Without that its level would stay after another app has copied something. Nothing is drawn for it in that time.

The image is set only when the step or the lock changes. A vault that changes in between does not measure the level again, so two redraws of the countdown are never less than a second apart. With 5 seconds, some steps fall between two looks and are not drawn.

The follower decides nothing about the copy. It reads `countdown` and `copy_is_current`, and "Clear clipboard now" calls `clear_owned`.

## The menu

| Row | Shown | German |
|---|---|---|
| 2 vaults open, or All vaults locked | always, cannot be picked | 2 Tresore offen, Alle Tresore gesperrt |
| Synced 3 minutes ago | where a vault syncs and was synced since the start, cannot be picked | Vor 3 Minuten abgeglichen |
| Last sync failed | in place of the time, while the last sync of a vault did not work | Letzter Abgleich fehlgeschlagen |
| Sync is waiting for you | in place of both, while a vault waits for a sign-in or an answer | Der Abgleich wartet auf dich |
| Quick Access, Open FerrisPass | always | Schnellzugriff, FerrisPass öffnen |
| Sync now | where a vault syncs, grey while everything is locked | Jetzt abgleichen |
| Clear clipboard now (7 seconds left) | while a copy of ours is on the clipboard | Zwischenablage jetzt leeren (noch 7 Sekunden) |
| Lock everything | while a vault is unlocked | Alles sperren |
| Settings, Quit | always | Einstellungen, Beenden |

Lines stand between the status, the two ways in, the commands on the vaults and the copy, and the last two rows.

The menu is built when it opens, so the seconds and the minutes are those of that moment. They do not run while it is open. A copy that stays has no seconds in its row.

**Several vaults.** The time of the last sync is the one that holds for every unlocked vault that syncs: with two of them the older time. If one of them has not been synced since the app started, there is no such line. A sync that runs does not take the time away. One that failed does: next to "Synced 3 minutes ago" nobody would look for a change that has not reached the cloud since. After a lock the line stays as it was before.

**Sync now** syncs every unlocked vault that can, in the background, and leaves Quick Access open. A vault that is syncing already is left alone. If the sign-in was not restored when a vault was unlocked, because there was no network for example, it is restored first, also for a vault that is not in view.

A check in the background never asks anything. If it meets a conflict, or a cloud copy that now takes longer to unlock, it leaves the sync waiting for the answer. "Sync now" looks for such a question first:

| What waits | "Sync now" |
|---|---|
| The vault in view has something to decide | brings the main window forward, where it waits under "Differences", and does not sync: another try would only meet the same questions. A sync that failed is tried again beside a question about the cloud copy. Beside one about the file nothing is sent before the answer |
| The answers about the vault in view could not be saved | brings the main window forward, which says why. Nothing is sent before they are in the file |
| The vault in view needs a new sign-in, or its cloud copy takes longer to unlock | opens the sync settings, where both are answered, and does not sync |
| A vault that is not in view waits for any of these | leaves that vault alone, but tries one again that waits for a save. The main window comes forward only if no other vault can sync |

While everything is locked, the row is there and grey if one of the vaults opened recently has a sync set up. The follower looks for the file with the sync settings and does not read it. The grey row gives its reason when the pointer rests on it: "Unlock a vault to sync".

**Clear clipboard now** does not wait for the auto-lock check the other commands go through. It shows nothing and takes no input, and it works without a main window. If another app has copied something since the menu opened, that stays.

Both are commands in the table (`app.sync_now`, `app.clear_copy`, see [p1a-03-action-registry.md](p1a-03-action-registry.md)). The table cannot know whether a vault syncs or a copy is there, so the menu leaves the row out itself.

## Name and value

The item has a name and a value for assistive technology, and never a title.

| State | Name | Value |
|---|---|---|
| Everything locked | FerrisPass, locked | |
| Unlocked, no copy | FerrisPass, unlocked | |
| A copy that is cleared later | FerrisPass, something copied is on the clipboard | 7 seconds left |
| A copy that stays | FerrisPass, something copied is on the clipboard | |

The name comes with the image, as before. The value is set on the button. A change of the value, or of the image under the same name, makes AppKit post no accessibility notification, so VoiceOver has nothing to announce as the seconds go by. This was measured in a small program with a status bar button of its own, by counting the calls of `NSAccessibilityPostNotification`: none for four new values and five new images, one for a call made by hand as a check. Read through the accessibility API, that button gives the name as its description and the value as its value.

Setting the value takes one more `unsafe` block in `src/platform/status_item.rs`, because AppKit accepts an object of any class there. The module now has seven unsafe sites.

## No names

The menu is built from `Facts`: how many vaults are unlocked, whether one syncs and when, and the time of the copy. It holds numbers and times only. A test opens two vaults whose file name, folder, group, entry, sync account, remote file and error text each carry a marker, goes through every state in both languages, and looks for the markers in every name, value, status line, row and reason the item was given.

## What the tests hold

| Test | Fails when |
|---|---|
| `every_step_of_the_level_fills_the_shell_further`, `the_level_replaces_the_keyhole` | a step adds clearly more or less than the others or leaves a gap, the last one keeps the keyhole, or the full one has a hole |
| `every_pixel_is_black_with_alpha_only`, `the_outer_point_stays_clear`, `the_png_decodes_to_the_same_pixels` | one of the ten images is no template image or touches the edge |
| `eight_steps_divide_the_time_the_settings_give` | a step is longer or shorter than an eighth, for times from a second to a day |
| `the_level_is_redrawn_at_most_once_a_second_and_only_for_a_new_step` | two redraws are closer together, also while vaults change |
| `nothing_runs_without_a_copy` | the clipboard is asked or a timer runs before a copy, after it was cleared or after something newer replaced it |
| `the_level_goes_within_a_second_when_another_app_copies` | level, name, value or row stay longer, with a clear time and with "Never" |
| `the_item_never_reads_the_clipboard` | the item asks for more than the change count, or its code has another way to the clipboard |
| `the_name_stays_while_the_seconds_are_the_value`, `a_new_value_is_never_announced` | the name changes with the seconds, or the module posts a notification |
| `the_item_never_has_a_title` | the button is given any text |
| `the_menu_reads_from_top_to_bottom_in_both_languages`, `the_menu_gives_the_seconds_left_at_the_moment_it_opens` | a line or a row is missing, moves or gives an old time |
| `sync_now_brings_a_waiting_question_forward`, `a_cost_question_in_view_leads_to_the_settings_and_stays` | a question that came up in the background is taken for a sync that can be tried again |
| `a_vault_in_view_that_asks_something_is_not_pushed`, `a_parked_vault_with_a_question_waits_and_is_not_pushed` | a vault is uploaded again only to meet the same question |
| `a_failed_sync_is_tried_again_beside_a_question` | an open question about the cloud copy keeps a sync that failed from another try |
| `answers_that_are_not_saved_hold_the_sync` | "Sync now" does nothing the first time after answers could not be saved |
| `a_parked_vault_that_waits_for_a_save_is_tried_again` | "Sync now" passes over a vault that is not in view although its save can have gone through, or brings the main window forward for it while another vault syncs |
| `sync_now_restores_the_sign_in_of_a_parked_vault`, `sync_now_finds_out_that_a_parked_vault_never_synced` | "Sync now" is offered for a vault that is not in view and does nothing for it |
| `what_is_wrong_with_the_sync_takes_the_place_of_its_time`, `a_failed_sync_is_told_and_leaves_the_last_time` | the menu gives a time while a change has not reached the cloud |
| `no_name_from_a_vault_reaches_the_item_or_its_menu` | a marker shows up |

These rules were taken out one at a time, and each time a test failed:

| Deliberate change | What caught it |
|---|---|
| Put a file name in the name, the value, a status line or the reason of a row | `no_name_from_a_vault_reaches_the_item_or_its_menu` |
| Put the seconds in the name | `the_name_stays_while_the_seconds_are_the_value` |
| Look only at a copy that counts down, or take any copy the service made for a current one | `the_level_goes_within_a_second_when_another_app_copies` |
| Go on looking without a copy | `nothing_runs_without_a_copy` |
| Measure the level again whenever a vault changes, or set the image on every look | `the_level_is_redrawn_at_most_once_a_second_and_only_for_a_new_step` |
| Keep the level while locked | `a_locked_item_shows_no_level` |
| Round the steps down | `eight_steps_divide_the_time_the_settings_give` |
| Give the button its name as a title, or the item a variable width | `the_item_never_has_a_title` |
| Announce a new value | `a_new_value_is_never_announced` |
| Leave the status lines enabled | `the_menu_is_built_as_it_opens_and_its_lines_cannot_be_picked` |
| Let "Clear clipboard now" wait for the auto-lock check | `clear_copy_now_needs_no_window` |
| Offer "Sync now" where nothing syncs, or enable it while locked | `a_vault_without_sync_and_an_empty_clipboard_leave_nothing_behind`, `the_lines_follow_the_vaults` |
| Give the newest of several sync times, or keep quiet about the sync of a parked vault | `the_overview_gives_the_time_that_holds_for_every_vault`, `observers_hear_about_a_parked_vault_too` |
| Make all steps equally high | `every_step_of_the_level_fills_the_shell_further` |
| Take a put-off conflict, or a question about the unlock cost, for a sync that failed | `sync_now_brings_a_waiting_question_forward` and the tests on a waiting question in `sync_all.rs` |
| Restore the sign-in of the vault in view only | `sync_now_restores_the_sign_in_of_a_parked_vault` |
| Go on offering "Sync now" for a vault that turned out to have no sync set up | `sync_now_finds_out_that_a_parked_vault_never_synced` |

## Limits

- A question that only comes up during the sync does not take the screen from the app in front. It waits under "Differences", as after a check in the background, the line in the menu says that the sync waits, and the next "Sync now" brings the window forward.
- When the main window comes forward for a vault that is not in view, it does not say which vault waits. While another vault can sync, it does not come forward for the waiting one at all; the line in the menu says that one waits.
- When another app copies something, the row "Clear clipboard now" can stand in a menu opened within the same second. Picking it then clears nothing.
- "Synced ... ago" counts from this start of the app. A vault that was synced yesterday and has not been since has no line.
- The English line says "vaults open", where every other text says that a vault is unlocked. The glossary allows it for this one line.
- The reason for the grey "Sync now" is a tooltip.

## How to check this on a Mac

Use a test vault, and set "Clear clipboard after copy" to 30 seconds.

1. With a browser in front, copy a password from Quick Access. The shell fills and runs down in eight steps while the browser stays in front. Compare the steps on a light, a dark and a tinted menu bar, on a display with 2x and one with 1x.
2. Copy again, then copy a word in the browser. The keyhole is back within a second.
3. Set it to "Never" and copy. The shell is full and stays full. Copy a word in the browser: the keyhole is back.
4. Right-click while a copy runs. Read the lines, check that they cannot be picked, and choose "Clear clipboard now". Paste in the browser: nothing comes.
5. With a vault that syncs, choose "Sync now" and open the menu again: "Synced just now". Lock everything: the row is grey, and resting on it gives the reason.
6. Turn VoiceOver on, copy a password and move to the item (Control-Option-M twice). It reads the name and then the seconds. Stay on it for five seconds: it says nothing by itself.
