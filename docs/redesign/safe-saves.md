# Saving without losing a change

Three ways to lose a change are closed. The entry editor used to write the whole entry it had opened, over whatever a sync had changed in it meanwhile. A save that failed was only tried again at the next lock. And a vault whose file another program had written could not be saved at all any more: all that was left was to give up the changes.

There is no new screen. The editor has a question for the first, in the look of the old window's other questions. The status bar and the locked screen say more about the second, and a small sheet over the vault says what to do about it. The third brings both sides together, and where it can't decide it asks on the conflict screen of the sync. The parts underneath belong to no window, so the new windows can use them.

## An edit is written field by field

`src/keepass/document/entry_edit.rs` knows three versions of each field: what the entry held when the editor opened, what the editor holds, and what the entry holds now.

| Changed | What happens |
|---|---|
| only here | the editor's value is written |
| only elsewhere | the new value stays |
| on both sides to the same value | nothing is written |
| on both sides to different values | a question, and nothing at all is written before it is answered |

`merge_edit` decides this. It is a pure function over three drafts. It takes the opened draft apart by field names, so a field that is added to `EntryDraft` has to be compared before the code compiles again.

- **Extra fields**, those of an SAP system among them, are compared by their key. Their text and their protection are two things: one side may change the text and the other the protection. An extra field needs a name of its own: one called "Password" would replace the password past every question, and of two with one name only the last would be left. `check_names` refuses both, in the editor, for a new entry and on the command line. Blanks around a new name are dropped. A field that has them in the vault keeps them.
- **Tags** are a set. What was added here is added, what was taken away here is taken away, and the rest stays. That never needs a question. The favorite mark is a tag.
- **The folder** is a field too. An entry that was moved elsewhere stays there unless it was moved in the editor as well; then it is a question.
- **Icon and expiry** are not in the draft. The editor does not write them.

`VaultDocument::save_edit` compares and writes in one step on the entry as it is at that moment, all of it or nothing, as one earlier version in the entry's history. A field nobody touched is not written at all, so its protection stays as another client set it.

**An answer counts for the value it was given to.** `OpenedEntry::answered` makes the other value the one the editor opened with. A field that keeps the typed value differs from it and is written. If the entry changes once more, between the question and the answer or between the answer and the write, the new value differs too and is asked about again. The same goes for a deleted entry: an answer counts for that deletion, not for a later one.

**A deleted entry** is not brought back without a question. In the Trash: "Put it back and save". Deleted for good: "Save as a new entry"; that one starts without the icon, the attachments and the earlier versions of the old one. The draft stays in the editor all the while.

### In the editor

`src/ui/legacy/shell/entry_edit.rs` holds the opened entry, the questions and the answers; `src/ui/legacy/screens/entry_question.rs` draws them. Each question is one sentence, the other value and two buttons. The other value of a secret is covered by a fixed number of dots until its eye is clicked. A field another client has protected is a secret there too, also the username or the notes. Taking the other value takes its protection too, also where the person had turned that off. The questions stay in their place until all of them have an answer, so a double click never answers the next one. With more than one, a line above them says how many are left, since only the first few are in view. With the last answer the save goes on.

A text field of one line drops line breaks, and it shows "Untitled" for an entry without a title. So the editor remembers for each field the value it was filled with and what the field showed of it. While the field shows the same, it stands for the whole value; as soon as it shows something else, for exactly what is typed. An answer does not change that: "Keep mine" writes what is on the screen, and "Take the other one" fills the field anew, line breaks included. Before, every save joined the lines of notes with more than one, and gave an entry without a title the name "Untitled".

A save that is refused, for a missing title or a name that is taken, leaves the open questions where they are, and the foot of the form, which is always in view, says why. The folder in the editor is the one the entry was in when the editor opened, like the other fields.

### Other places that wrote from an older copy

| Place | Before | Now |
|---|---|---|
| `ferrispass-cli entry update` | wrote every field again, "Untitled" as a title, and two earlier versions | `VaultDocument::change_entry` writes the fields the patch names, as one version |
| downloading website icons | could put its icon over one that came with a sync during the download | `set_fetched_icon` sets it only if the entry has none and still has the address |
| renaming a folder | wrote the name it had opened with over a new one | a name nobody touched is not written; a name changed on both sides is said once before it is replaced; the name is forgotten with the dialog |

Duplicating, the favorite mark, moving, deleting and restoring act on the entry as it is. The password generator only fills the field. A merge checks that the vault has not changed before and after its save. Restoring an earlier version does not exist yet and has to go through `change_entry` or `save_edit`.

## A failed save is tried again

`src/app/services/save_retry.rs` is there from the start of the app. A vault waits in it while its changes are not in its file and nobody is writing them: in front, behind another vault, or behind the lock.

| When | What |
|---|---|
| 5 seconds after the first failure | the first try |
| after each further failure | twice the pause before, up to 5 minutes |
| the Mac wakes up, a lock, "Save again" or Command-S | all waiting vaults at once; the pauses start small again |
| the failure needs a person | one try every 5 minutes |
| the same save can never work, or somebody has to choose first | no try by itself, also not after a wake-up or at a lock; one when somebody asks |

What waits is a number and a timer, nothing of the vault. With nothing to save there is no timer. The app cannot tell when the network comes back, so a file on a server waits for its next try.

**A file that is written and only not confirmed** is not written again. The next try reads it, makes sure that it is still ours, and asks macOS once more. Writing it each time would give it other bytes and send them to every other device. A change in between makes it an ordinary save.

**A merge whose save failed stays with the vault**, so the next try writes the merge and the push follows. Only if the vault was changed while a merge without a question was being saved does that change win, and the next sync brings the other side again. A conflict of the sync that was settled by hand goes into the vault before it is saved, as an answer about the file does. An edit right after it comes on top of it, and nobody is asked twice.

A try is an ordinary save. There is one writer for each file, and a vault with a writer does not wait. The check whether another program changed the file is the same, so trying again never replaces such a file; it merges with it, as the next section says. A discard stops a try as it stops any other save, and nothing is tried after it.

**The push to the cloud** that was to follow the failed save comes with the one that works. Nobody asked for it just then, so it does not open the conflict screen over other work. The conflict waits as one from a background sync does.

**Nothing takes longer because of it.** A lock does not wait for a try. A vault behind the lock leaves memory with the first try that works, where it used to stay until somebody came back. A try can hang, for example on a network folder that is gone. The ways out that the failure opened stay open meanwhile: discarding the changes, and quitting. Quitting is refused once, with what it costs and with the name of every vault it goes for. Whoever asks again may quit. That mark ends when everything is saved, with every new change and with every other vault that fails: none of them was in the warning.

## A file that another program changed

KeePassXC, a cloud folder or a second Mac can write the file while its vault is open here. The next save finds other bytes than the ones it knows, and brings both sides together instead of stopping there. `src/app/state/changed_file.rs` does it with the merge engine and the conflict screen of the sync. `src/app/state/merge_save.rs` is the half that both share: what becomes of the vault once the save of merged content has ended.

1. The save stays the one writer of the file and reads what is there now, with the key of the vault (`VaultDocument::changed_file_reader`).
2. That is merged with the vault as it is by then. The result is written over exactly the bytes that were read, and over nothing else. A discard stops it at any point before that.
3. If the file changes once more in between, the round starts again, three rounds at most. After that it is a failed save like any other, and the next try comes after 5 seconds.
4. If somebody edits the vault while the merge is written, the file has the other side and the vault doesn't. The save goes on with another round. From the first look at a changed file until a save is through, the vault counts no state of the file as its own, so no save can replace what the vault lacks.

| In the file | What happens |
|---|---|
| something else was changed than here, or added, moved or deleted | both are saved, and one sentence says that another program had changed the vault too |
| the same thing was changed, at another time | the later change stands, the earlier one is an earlier version of the entry, as in a sync |
| the same thing was changed, and nothing says which is newer: the same time, none, or one in the future | the conflict screen asks, with "Your version" and "In the file" |
| nothing that is new here | the vault is saved, and nothing is said |
| another password or key file | nothing is written; the text says how to get to the new password |
| damaged, half written or no vault | nothing is written; the timer looks again, since a cloud folder may still be writing |
| an older KeePass format | nothing is written; once KeePassXC has converted it, "Save again" merges |
| larger than 250 MB, more in it than FerrisPass can hold in memory, folders nested too deep, or a cost of unlocking beyond what FerrisPass ever gives | nothing is written; the text says what to change in the other program, and "Save again" merges |
| a cost of unlocking that nobody has allowed | nothing is written; the lock screen asks, as for any vault |

How the file is encrypted is up to whoever changed it last. FerrisPass has no setting for it and keeps what the file has.

**The icons of the file** are decoded where it is read, in the background, and kept with what was read. Those the vault has already are not decoded a second time. A merge has every icon from one side or the other, so both the merge and an answer find theirs decoded, and the window never waits for a picture. "Discard changes and lock" stops that work before the next icon. The answer to a conflict of the sync is put in place without decoding anything; an icon only the cloud has shows as a letter until the save, which decodes it in the background, is through.

**The question** comes up after a save somebody asked for, in the vault in front, where it is seen and with nothing else open: not without a visible main window, not over a form, not after a try by the timer, not for a vault behind another one. "Later" puts it away, and the status bar goes on with "Choose...". What was read from the file is kept only while the question is on the screen: closing it, another vault or a lock drops it, and closing the window locks. While it is up no other save of that vault runs. If the file has changed once more, that save could settle the same thing past the person who is just choosing.

**The answer** goes into the vault first and is then saved over the bytes the question was about. So an edit right after it comes on top of it, a failed save tries again with it, and behind the lock it can be written or discarded like any other change. It counts only for what was asked. If the vault has changed since the question came up, the question comes again. If the file has, the save merges with what is there now. What was chosen counts as changed just then, so the same thing is not asked about again, unless the file says it was changed at a time that is still to come.

**Behind the lock** a merge without a question goes through like anywhere else, and the lock ends with it. With a question the vault waits, and the button is "Unlock...". It leads to the ordinary lock screen. The password the vault had at the lock, or Touch ID, brings it back with its changes, and the question comes up. The same way leads back to a vault whose file has a new password, to look up what was changed. The new password alone doesn't open anything there: that would be a second copy of the vault next to the unsaved one, and the screen says so. If the vault was opened without a key file, none is suggested for it, also if one lies next to the file. "Back" leads to the screen where the changes can be discarded. If a try saves the changes while the password is being checked, the screen says that, as a hint and not as an error, and asks for it once more. Nothing more is kept behind the lock than before. The vault waited there already, and what a try reads and merges goes with the try.

**A new master password** goes into the file with the same save. If the file has changed, the password goes in with the merge or with the answer, and the vault takes it in the same step. Until then both have the old one. If nobody answers, the change has failed. If the password was all that was not in the file, the vault counts as saved then, and a lock doesn't wait for it. Whatever way a save or a merge ends, the change has an end with it or goes along with another save that waits. A save whose place as the writer went to somebody else still tells the vault which password the file has.

**A synced vault** merges with the file here first. The push that follows finds what is new in the cloud, and the sync merges that as always. If the file changes while the merge of a sync is being saved, that save fails, and the next try merges with the file. A merge that brought something from the file is pushed, also after a save nobody asked for. While a question about the file is on the screen, no sync puts its own in its place, and none changes the vault. What a sync finds in the cloud then waits for the save after the answer. That is no failure and doesn't look like one: `SyncStatus::Waiting` is a gray chip, "Syncs with the next save", with a sentence that sends whoever has a question in the main window there. The answer counts as a new change, so the sync after it doesn't ask about the same thing again. A change of the password that ends without an answer has no save after it. If an earlier save had left its push to that one, the sync waits in the same way, and the next save sends everything: the file is another program's by then, and a push would only find that. If the cloud has everything, the sync is as it was before the question.

**The words of the question.** `src/keepass/merge/words.rs` has the names of the rows (`FieldName`) and the words in their values, such as "(not set)" and "••• (9 characters)", with their texts in `locales/save.yml`. The conflict screen of the sync shows the same rows. `ferrispass-cli sync` prints the names of the rows too, and the plan it asks to confirm is hashed from them. What it prints is an interface, so there they keep the English names they have always had, `FieldName::in_english`. A value never leaves the screen.

- A folder is shown with the folders it is in. The outermost one is the vault itself and mostly has no name; then it is left out.
- Two values that read the same, such as two passwords of one length, say whose they are. Each setting in the row "Settings of the entry" does that for itself.
- An id is shown only where two folders with the same name are the choice.
- Dates are those of this Mac, as in the head of the columns.

### What the screen says

`SaveTrouble` in `src/keepass/save_trouble.rs` is the reason, without a path and without a text of macOS. `src/ui/vm/save.rs` has the sentences for it.

| Reason | What it takes (`Remedy`) |
|---|---|
| the disk is full | time |
| another program is using the file | time |
| the file is written, and macOS did not confirm it | time |
| anything else, such as a disk that gives an error | time |
| no permission to write | a hand |
| the file or its folder is gone | a hand |
| the file has a second name (a hard link) | a hand |
| another program changed the file again and again while it was merged | time |
| the file is damaged, half written or no vault | time |
| an older KeePass format that FerrisPass only reads | a hand |
| another program made the file larger than 250 MB, put more into it than fits in memory, or nested its folders too deep | a hand |
| another program made it cost more to unlock than FerrisPass ever gives | a hand |
| the same thing was changed here and in the file | a choice, with the vault unlocked |
| the file has another password or key file | the same save never works |
| the file costs more to unlock than anybody has allowed | the same save never works |
| another file has the vault's name now, or the merge engine refuses this one | the same save never works |
| the vault has grown larger than 250 MB, or holds more than FerrisPass could open again | the same save never works |

"FerrisPass keeps trying while it is running" stands only where that can help. Elsewhere stands what to do. Where the same save never works there is no "Save again" either. Command-S still tries: the file may be the old one again. Behind the lock nobody can look up a change, delete an entry or choose, so where that is needed the screen says to unlock the vault, and "Unlock..." stands in the place of "Save again". Discarding the changes is the quiet second way.

**The status bar has room for a few words.** It says the reason in short, "Not saved: file is gone", and next to it stands "What to do". The reason is never cut off, not in the narrowest window with large text; the number of entries on the left makes room for it. With two versions the button is "Choose..." and leads straight to the question.

**"What to do" opens a sheet** over the vault (`src/ui/legacy/screens/not_saved.rs`). It says why, that the changes are still here, and what happens next or what to do, and has "Save again" where that can help. Where only macOS knows the reason its error stands below. VoiceOver reads each sentence as one. Tab stays in the sheet, Return presses its default button, and Escape or a click next to it closes it. While FerrisPass tries again the text stays. Once the vault is saved the sheet goes by itself, and a lock or another vault takes it away. `vm::save::sheet` decides what it says, so the new window can take that over.

**Behind the lock nothing moves while a try runs.** The text stands above the middle and the buttons below it, so a longer sentence moves no button. The reason stays, and a button that can't be pressed for the moment is dimmed and keeps its place. If more than one vault failed, text and buttons are about the same one: a vault that saving again can help comes first, and then the one unlocked first. Giving up the changes gives up those of every vault, so nobody is told to while one of them can still be saved.

## Tests

| Test | What it holds |
|---|---|
| `each_field_is_written_only_when_this_side_alone_changed_it`, `an_extra_field_is_compared_by_its_key`, `tags_are_added_and_taken_away_one_by_one` | the rules of the merge, as tables |
| `no_changed_value_is_lost_without_a_question`, `an_answer_counts_for_the_value_it_was_given_to` | the same for any three versions, as property tests |
| `a_question_writes_nothing_and_its_answer_writes_that_field`, `a_change_between_the_answer_and_the_write_is_asked_about_again` | all or nothing, on the entry as it is |
| `an_untouched_field_keeps_its_protection_and_a_changed_one_too`, `an_edit_that_changed_nothing_leaves_no_trace` | what an edit leaves alone |
| `an_entry_moved_elsewhere_stays_there_unless_it_was_moved_here_too`, `the_folder_in_the_editor_is_the_one_it_opened_with`, `a_deleted_entry_comes_back_only_when_asked_to`, `an_entry_deleted_for_good_is_saved_as_a_new_one_only_when_asked_to` | moved and deleted entries |
| `nothing_here_prints_a_value`, `the_other_secret_is_covered_until_its_eye_is_clicked`, `a_lock_takes_the_held_entry_and_the_questions` | the secrets in it |
| `keeping_mine_writes_what_is_on_screen`, `taking_the_other_value_keeps_its_line_breaks`, `an_answer_reaches_the_field_it_was_asked_about`, `the_other_title_fills_an_empty_one`, `a_missing_title_does_not_answer_for_a_deleted_entry` | an answer, as the person sees it |
| `an_extra_field_with_a_name_that_is_taken_is_refused`, `an_extra_field_needs_a_name_of_its_own` | the names of extra fields |
| `a_field_another_client_protects_is_covered_in_its_question`, `a_secret_that_is_taken_over_stays_covered`, `taking_the_other_value_takes_its_protection_back`, `keeping_mine_takes_no_protection_away` | secrets that another client made |
| `saving_writes_what_was_typed_and_keeps_the_rest`, `each_question_waits_for_its_own_answer` and the others in `src/ui/legacy/shell/entry_edit/tests.rs` | the editor over it |
| `an_update_writes_only_the_fields_it_names`, `a_fetched_icon_goes_only_to_the_entry_it_was_fetched_for`, `a_folder_renamed_elsewhere_keeps_that_name_or_says_it_once`, `a_folder_dialog_knows_what_was_typed_and_what_is_there` | the other places |
| `a_failed_save_is_tried_again_after_five_seconds`, `the_pauses_double_up_to_five_minutes`, `other_changes_do_not_put_the_next_try_off`, `a_save_that_cannot_work_alone_is_tried_rarely` | when the next try comes |
| `a_wake_up_tries_at_once`, `asking_for_a_save_tries_every_vault_at_once` | what makes it come at once |
| `a_vault_behind_another_one_is_tried_too`, `a_save_that_fails_behind_another_vault_is_heard`, `a_try_behind_the_lock_ends_the_wait` | vaults nobody looks at |
| `a_vault_has_one_save_at_a_time`, `a_file_with_another_password_is_never_written_over`, `nothing_is_tried_after_a_discard` | what a try must not do |
| `a_running_try_leaves_the_ways_out_open`, `quitting_asks_again_after_every_new_failure`, `the_warning_before_quitting_ends_when_everything_is_saved`, `an_edit_during_the_try_that_works_starts_afresh`, `an_edit_while_a_merge_is_written_starts_afresh`, `a_first_save_beside_a_failed_one_only_has_to_end` | discarding and quitting |
| `a_file_that_waits_for_its_confirmation_is_not_written_again`, `a_merge_that_waits_for_its_confirmation_is_not_written_again` | a file that is only not confirmed |
| `a_merge_whose_save_failed_is_what_the_next_try_writes`, `an_unsaved_merge_stays_unless_the_vault_was_changed` | a merge whose save failed |
| `the_buttons_behind_the_lock_stay_in_place_while_a_try_runs`, `the_screen_behind_the_lock_stays_the_same_while_a_try_runs`, `the_vault_that_is_named_is_the_one_that_is_explained`, `text_and_buttons_behind_the_lock_are_about_the_same_vault`, `a_discard_cannot_be_confirmed_while_a_try_publishes` | the screen behind the lock |
| `the_push_of_a_failed_save_comes_with_the_one_that_works` | the push, and that it asks nothing |
| `what_only_one_side_has_stays` | an entry, a folder, a deletion and an attachment on one side only, each way |
| `the_later_change_stands_and_the_other_is_an_earlier_version`, `new_encryption_settings_of_the_file_stay`, `a_file_with_nothing_new_is_not_worth_a_word` | a merge with the file that asks nothing |
| `a_write_in_between_starts_the_round_again`, `a_file_that_keeps_changing_waits_for_the_timer` | a third write at every step of the save |
| `an_edit_during_a_merge_loses_nothing`, `what_the_vault_lacks_after_an_edit_is_never_written_over`, `a_discard_stops_a_merge`, `a_discarded_merge_leaves_the_next_save_alone` | an edit or a discard at every step of it |
| `the_same_thing_changed_on_both_sides_is_a_question`, `an_answer_counts_only_for_what_was_asked`, `a_question_that_is_put_off_comes_back_when_somebody_saves`, `a_question_does_not_come_up_over_other_work`, `a_question_nobody_can_see_does_not_come_up`, `the_question_leaves_nothing_behind`, `the_question_goes_with_the_window` | the question |
| `an_edit_right_after_an_answer_to_the_sync_keeps_it`, `an_answer_to_the_sync_is_kept_until_it_is_written`, `an_answer_to_the_sync_counts_only_for_what_was_asked` | the same for the sync |
| `a_merge_with_the_file_decodes_new_icons_in_the_background`, `an_edit_during_a_merge_decodes_nothing_on_the_main_thread`, `an_answer_shows_its_icons_at_once`, `the_icons_of_an_answer_to_the_sync_follow_it`, `a_discard_stops_decoding_the_icons_of_the_file`, `a_file_whose_icons_were_given_up_is_not_merged_with`, `an_icon_nobody_has_decoded_waits_for_the_background` | where and when icons are decoded |
| `the_command_line_keeps_its_names_whatever_the_screen_says`, `a_person_reads_the_question_in_their_language`, `a_folder_is_shown_without_an_empty_step`, `each_setting_of_an_entry_tells_the_two_sides_apart`, `the_id_of_a_trash_shows_only_where_the_names_are_the_same`, `an_expiry_is_shown_in_the_time_of_this_mac`, `a_size_is_exact` | the words of the question |
| `an_edit_right_after_an_answer_keeps_it`, `a_write_right_after_an_answer_is_not_replaced`, `an_answer_about_a_time_to_come_is_the_last_word`, `an_answer_is_written_or_discarded_behind_the_lock`, `a_save_leaves_the_open_question_alone` | the answer, with an edit, another program, a lock or a discard at every step |
| `a_change_made_while_a_merge_fails_is_saved_at_once`, `a_merge_without_its_vault_leaves_the_next_save_its_turn`, `a_merge_keeps_two_sessions_of_a_file_apart` | who saves next |
| `a_locked_vault_is_merged_without_anybody`, `a_question_waits_behind_the_lock`, `touch_id_brings_back_a_vault_with_unsaved_changes`, `a_held_vault_is_asked_for_with_its_own_key_file`, `a_vault_that_was_saved_during_its_unlock_says_so`, `changes_that_were_saved_meanwhile_are_no_error`, `what_was_saved_meanwhile_is_said_as_a_hint`, `the_held_key_is_gone_before_the_file_is_opened`, `another_vault_hears_nothing_of_a_locked_one`, `a_word_about_a_merge_waits_for_an_open_vault_and_goes_with_a_lock`, `the_lock_screen_leads_back_to_the_unsaved_changes` | behind the lock |
| `a_file_with_another_password_stays_and_so_do_the_changes`, `a_file_with_a_key_file_stays`, `what_is_no_vault_of_ours_is_never_replaced`, `a_cost_nobody_allowed_is_not_paid`, `the_lock_screen_asks_about_the_new_cost`, `a_vault_of_the_older_format_is_saved_once_its_file_was_converted`, `a_file_that_grew_too_large_elsewhere_waits_for_a_smaller_one`, `a_file_beyond_the_limits_is_not_called_damaged`, `a_limit_is_no_damage`, `a_vault_that_grew_is_told_apart_from_a_file_that_did` | files that are not merged with, and what helps |
| `a_synced_vault_gets_both_sides`, `the_question_about_the_file_comes_before_the_cloud`, `a_sync_waits_for_the_answer`, `a_sync_that_waits_for_the_vault_is_no_failure`, `a_sync_that_waits_does_not_look_failed`, `what_came_from_the_file_reaches_the_cloud_after_a_confirmation` | the file and the cloud copy both changed |
| `a_merge_is_told_once`, `the_question_can_wait_and_is_a_click_away`, `the_password_leads_from_behind_the_lock_to_the_question` | the same in the window, with mouse and keyboard |
| `each_failed_save_has_its_name`, `only_a_failure_that_can_pass_gets_a_promise`, `a_locked_vault_gets_no_advice_that_needs_it_unlocked`, `the_lock_screen_names_the_reason_of_the_save_that_failed` | the reasons and their sentences |
| `nothing_of_a_reason_is_cut_off`, `the_sheet_is_a_press_away`, `the_sheet_says_all_of_it`, `the_keyboard_stays_in_the_sheet`, `the_sheet_stays_until_the_vault_is_saved`, `the_sheet_goes_with_its_vault`, `the_sheet_is_not_left_over_another_vault`, `saving_again_from_the_sheet_leads_to_the_question` | the status bar and the sheet, with mouse, keyboard and VoiceOver |

## Limits

- Notes are a field of one line in the old window. Editing notes with more than one line there still joins the lines; leaving them alone no longer does.
- Only a save looks at the file. An unlocked vault that nobody changes goes on showing what it had when its file changes.
- With a new password or key file in the file the person has to note the changes, discard them and unlock the vault again. FerrisPass doesn't ask for the new one to merge with it.
- If the cloud dates a change in the future, an answer about it is asked for once more when the vault is edited while that answer is being saved. Nothing says which one is newer then.
- The icons of one vault share a fixed amount of work. If both sides together have more than that, some show as a letter, as in any vault with that many.
- The texts around the rows on the conflict screen of the sync are English in both languages, like the rest of the old window.
- A merge is refused if the vault has the same attachment stored twice, as duplicating an entry does. The library takes one copy for the other. It is the same for a sync and has to be solved there.
- Converting a file with attachments from the older format in KeePassXC changes how they are protected and not the time of the entry. The save after it asks about each of these entries, and either answer is right.
- Moving an entry counts as a change of the whole entry when two devices are merged, here and in KeePassXC. An older edit from the other device then loses to the later move and is kept as an earlier version of the entry. The library refuses a merge in which only the time of the move has changed, so this has to be solved there.
- While macOS has not confirmed a written file, the warning before quitting says that the changes are not in the file. They are there, only not for certain.
- For a failure without a better name, the sheet and the hover text of the status bar have the error of macOS in English.
- A save that hangs on its first try holds up quitting, as before; only a repeated one does not.
