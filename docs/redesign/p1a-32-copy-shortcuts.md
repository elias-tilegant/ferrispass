# P1a.32: Copy shortcuts and rules for secrets

Command-C used to copy the password. It is the key people press without looking, so it now copies the user name, and no key acts on a secret of a row the user has not had in view. The old main window follows the same keys.

| Keys | Copies | Before |
|---|---|---|
| Command-C | the user name | the password |
| Shift-Command-C | the password | the user name, in quick access only |
| Option-Command-C | the one-time code | the same, in quick access only |
| Shift-Command-U | the user name, in the main window | the same |

The keys come from the command table (`src/app/registry/commands.rs`) and the bindings in `src/app/actions.rs`. Shift-Command-U has an action of its own, `CopyUsernameFormerKey`, which does the same: macOS shows the first key of an action in the menu bar and GPUI the last one in a context menu, and with one action for both keys one of the two menus would show the old key.

## Command-C

In quick access Command-C copies the user name. The search field has the keyboard unless Tab takes it to a card or a button. With text selected in the field while it has the keyboard, Command-C copies that text the way any field does: a plain copy, not marked as a secret and not cleared by the timer. The preview shows ⌘C next to the user name all the time, so the bar confirms the other meaning, "Selected text copied". `search_text_is_selected` in `src/ui/windows/panel/view.rs` decides, and the panel hands the key back to the field. After Tab the text stays selected, but no copy reaches the field, so Command-C is the user name again. Cut in the search does nothing, as before.

In the locked panel the copy keys do nothing. What is typed there sits in the buffer for typed-ahead text, which has no selection and no way to the pasteboard.

In the main window Command-C copies the user name while no text field has the focus. While a dialog lies over the entry, the copy keys copy nothing and say so: Shift-Command-C and Option-Command-C are bound in no text field, so without that they would reach the entry behind the dialog.

## Production systems

From an empty search a production system can be selected without anyone having picked it, because it is a favorite or was used last. A copy key then copies nothing at first: the bar asks "Production: to copy, press ⇧⌘C again", with the system and the user behind it, and the same key again copies. A click on a card asks in the same way, "Production: click again to confirm". Once the row is picked, with the arrow keys, Command-1 to Command-9, a click on it or such an answer, or found by a search, a copy goes at once. The rule is `asks_first` in the command table; how the question works is in [p1a-10-quick-access.md](p1a-10-quick-access.md#the-question-before-a-production-system).

A pick counts until the panel closes. The search and its selection stay for two minutes, so the same production system may be selected when the panel opens again, but it has not been picked then.

## The row has to be in view

Whatever touches a secret, and a copy of the user name, works once the selected row has been fully in view for 300 ms and no vault is being unlocked. This covers Return, the copy keys, the rows of the action list and the clicks in the preview. A key that comes earlier is dropped, never made up for later. After a copy key the bar says "Nothing copied. Press again." where it would have confirmed the copy, and the row scrolls back into view. What the bar said about a copy goes when its entry is no longer listed, as after a sync, so it never stands under another entry.

`RowInView` (`src/ui/ds/components/row_in_view.rs`) keeps the time. The list notes with every frame whether the selected row lies inside it from its top to its bottom edge. The time starts again with another selection, another search, a row that was scrolled away and a panel opened again. Command-1 to Command-9 scroll the row into view, also when it is selected already.

`PanelVm::press` is the one place that asks for all of it, the availability from the table, the question before a production system and the time in view, and every copy and every action with a secret goes through it. One exact match still takes Return at once when Return opens a website or shows the entry. When it signs in or copies the password it waits like the rest.

## One-time codes

The code is masked in quick access and, since this step, in the main window too, as "••• •••" with the seconds it has left. A click, the menu or Option-Command-C copies it without showing it.

With less than five seconds left, a copy would arrive too late. It then waits and copies the next code when that one starts: the preview shows "New code in 3 s" and the bar "The new code will be copied. Esc cancels." The main window says both in the field. Escape, another selection or a lock ends the wait. In quick access so do another search and closing the panel, and in the main window a dialog that opens over the entry, which hides the countdown.

Anything copied meanwhile ends the wait too: in the same window, in the other one, as selected text or in another app. Otherwise the code would replace, seconds later, what someone copied last, and a password field would get a code. `Waiting` notes the generation of the clipboard when the wait starts, looks four times a second whether it has moved, and once more right before the code is written. An earlier copy that is cleared in that time moves the generation as well, but nobody copied anything, so the wait goes on.

In quick access the key that started the wait was allowed seconds ago, so `PanelVm::may_run` is asked when the next code starts. With the row scrolled away by then, or changed or moved by a sync less than 300 ms before, nothing is copied, and the bar says "Nothing copied. Press again." Scrolling away and back in time does no harm, and neither does a vault that is read again with the same entry in the same place.

A code that holds for less than ten seconds waits only in the second half of its time.

The copy is cleared after the time from the settings, and at the latest when its code ends, also with the timer at Never. The rules both windows share are in `src/app/services/one_time_code.rs`.

## Tests

Each rule was taken out once, and the tests named in the last column failed. The clock of the codes is a stand-in in tests and moves with GPUI's test clock.

| Rule | Taken out | Tests that failed |
|---|---|---|
| Command-C copies the user name, in the panel | `cmd-c` bound to Copy password in the panel | `each_copy_key_copies_its_own_value`, `cmd_c_copies_text_selected_in_the_search_the_ordinary_way`, `nothing_secret_leaves_an_unpicked_production_system_unasked` and six others |
| Command-C copies the user name, in the main window | `cmd-c` bound to Copy password there | `each_copy_key_copies_its_own_value_in_the_main_window` |
| Selected search text is copied the ordinary way | `search_text_is_selected` always false | `cmd_c_copies_text_selected_in_the_search_the_ordinary_way`, `a_wait_for_the_next_code_ends_with_escape_or_another_selection` |
| The bar says that it was the text | the copy of selected text leaves no note | the same two |
| Selected text counts only while the search has the keyboard | `search_text_is_selected` does not ask for the focus | `selected_text_counts_only_while_the_search_has_the_keyboard` |
| Nothing typed into the locked panel reaches the clipboard | a copy key that writes there | `no_copy_key_gets_the_typed_ahead_text_out_of_the_locked_panel`, `the_panel_never_touches_the_pasteboard` |
| No copy key reaches an entry behind a dialog | the main window does not look for one | `no_copy_key_reaches_an_entry_behind_a_dialog` |
| A copy from a production system nobody picked is asked about | the rule in `asks_first` | `nothing_secret_leaves_an_unpicked_production_system_unasked`, `every_secret_command_asks_on_a_production_system_nobody_picked`, `the_same_copy_key_again_copies_and_picks_the_row` and others |
| A pick ends with the panel | closing keeps it | `a_pick_does_not_outlive_the_panel`, `a_search_is_kept_for_two_minutes_after_the_panel_closes` |
| The row has to be in view for 300 ms | `row_was_seen` without the time | `nothing_secret_happens_before_the_row_was_in_view_for_300_ms`, `a_secret_waits_until_the_row_was_in_view_for_300_ms`, `another_row_has_a_time_of_its_own` and seven others |
| Nothing happens while a vault is being unlocked | `press` ignores it; the copies or Return do not pass it on | `nothing_secret_happens_while_a_vault_is_being_unlocked`, each time |
| A copy asks for permission | the copies run without `press` | `nothing_secret_happens_before_the_row_was_in_view_for_300_ms`, `nothing_secret_leaves_an_unpicked_production_system_unasked` and seven others |
| A refused copy says so | the refusals have no place in the bar | `nothing_secret_happens_before_the_row_was_in_view_for_300_ms` and four others |
| Return asks for it too | Return goes by the time of the results only | `nothing_secret_happens_before_the_row_was_in_view_for_300_ms`, `another_row_has_a_time_of_its_own` |
| The action list signs in by the same rules | its row signs in without asking | `another_row_has_a_time_of_its_own`, `nothing_secret_happens_while_a_vault_is_being_unlocked` |
| A refusal or a confirmation goes with its entry | the note stays when the entry is gone | `what_the_bar_said_about_an_entry_goes_with_it` |
| The user name waits like a secret | Copy user name taken out of `waits_for_the_row` | `the_same_commands_wait_for_the_row_to_be_in_view`, `nothing_secret_leaves_an_unpicked_production_system_unasked` and five others |
| A row that is cut off is not in view | `fully_in_view` ignores the edges | `cmd_numbers_bring_the_row_into_view_and_a_row_out_of_view_gives_nothing` and the three tests in `row_in_view.rs` |
| Command-1 to Command-9 scroll the row into view | no `reveal` when a row is picked | `cmd_numbers_bring_the_row_into_view_and_a_row_out_of_view_gives_nothing` |
| The time starts anew with another row | the time counts for any row | `another_row_has_a_time_of_its_own` and three others |
| The time starts anew when the panel opens again | closing keeps it | `a_panel_opened_again_starts_the_time_again` |
| The code is masked in quick access | the ring gets `masked` false (the preview takes no code since its rebuild, only the time it has left) | `the_preview_shows_the_user_and_hides_the_secret_and_the_code` |
| The code is masked in the main window | its row shows the digits | `the_code_is_masked_in_the_main_window` |
| A code about to end is not copied | `about_to_end` always false | `a_code_about_to_end_waits_for_the_next_one`, `a_code_about_to_end_waits_in_the_main_window`, `a_code_in_its_last_five_seconds_waits_for_the_next_one` and nine others |
| Escape, another selection and closing end the wait in quick access | each taken out on its own | `a_wait_for_the_next_code_ends_with_escape_or_another_selection` |
| The next code needs its row in view too | the code is written without asking again | `the_next_code_is_copied_only_with_its_row_in_view` |
| Reading the same results again ends no wait | the time in view starts again with every reading | `reading_the_same_results_again_does_not_end_the_wait` |
| A wait sleeps between two looks | no shortest sleep | `a_wait_sleeps_between_two_looks` |
| Escape, another entry, another copy and a lock end it in the main window | each taken out on its own; a lock also takes the selection away, so both places had to go for it | `a_code_about_to_end_waits_in_the_main_window` |
| A dialog over the entry ends it there | the main window does not look for one | `a_dialog_over_the_entry_ends_the_wait` |
| Anything copied elsewhere ends it, in quick access | the wait does not ask `overtaken` | `a_wait_for_the_next_code_ends_with_escape_or_another_selection` |
| Anything copied elsewhere ends it, in the main window | the wait does not ask `overtaken` | `a_code_about_to_end_waits_in_the_main_window`, `a_copy_in_quick_access_ends_a_wait_in_the_main_window` |
| Clearing an earlier copy does not end it | `copied_since` counts the clear as a copy | `clearing_an_earlier_copy_does_not_end_the_wait`, `clearing_an_earlier_copy_leaves_the_main_window_waiting`, `a_mark_notices_every_copy_but_not_our_own_clear` and two others |
| The copy goes when the code ends | `clear_after` ignores the end | `a_copied_code_is_cleared_when_the_code_ends`, `never_clearing_does_not_keep_a_code_that_has_ended`, `a_code_copied_in_the_main_window_never_outlives_itself`, `a_copied_code_is_cleared_when_it_ends_at_the_latest` |

## Limits

- The rules for production systems and for the time in view are rules of quick access. The main window has no bar to say why nothing happened; it acts on the entry whose details it shows.
- Copying or opening the address and showing the entry in FerrisPass touch no secret and wait for neither rule. When they are what Return does, Return asks for them on a production system nobody picked.
- A Return that came too early gets "Too early. Press ⏎ again." and not "Nothing copied", because it may not have been a copy.
- The seconds in the main window are drawn once a second, so its countdown can be up to a second behind the ring in quick access.
- The word next to the user name, "Username" in the main window and "User name" in quick access, stays as it is until the main window is rebuilt.
- The tests set the time with a stand-in clock and send the keys through GPUI. That macOS hands Shift-Command-C and Option-Command-C to the panel over another app needs a run on a Mac.

## To check on a Mac

1. Command-C on an entry, in quick access and in the main window, then paste: the user name. Shift-Command-C: the password.
2. Command-C in the locked panel after typing a few letters: the clipboard holds what it held before.
3. Option-Command-C in the last five seconds of a code: the countdown runs, the next code is on the clipboard, and it is gone when that code ends.
4. Escape during the countdown: nothing is copied and the panel stays open. Copying a word in another app during the countdown of the main window: the countdown ends and the word stays on the clipboard. macOS shows no paste prompt meanwhile, with "Paste from Other Apps" at its default: the wait reads only the generation of the clipboard, as clearing a copy already did.
5. Large text, a list that scrolls, the selected row scrolled halfway out: neither Return nor a copy key does anything with it.
