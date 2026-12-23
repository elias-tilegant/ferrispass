# Saving without losing a change

Two ways to lose a change are closed. The entry editor used to write the whole entry it had opened, over whatever a sync had changed in it meanwhile. And a save that failed was only tried again at the next lock.

There is no new screen. The editor has a question for the first, in the look of the old window's other questions, and the status bar and the locked screen say more about the second. The parts underneath belong to no window, so the new windows can use them.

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
| the same save can never work | no try by itself, also not after a wake-up or at a lock; one when somebody asks |

What waits is a number and a timer, nothing of the vault. With nothing to save there is no timer. The app cannot tell when the network comes back, so a file on a server waits for its next try.

**A file that is written and only not confirmed** is not written again. The next try reads it, makes sure that it is still ours, and asks macOS once more. Writing it each time would give it other bytes and send them to every other device. A change in between makes it an ordinary save.

**A merge whose save failed stays with the vault.** The person may have settled a conflict in it by hand, so the next try writes the merge and the push follows. Only if the vault was changed while the merge was being saved does that change win. Then the sync after it finds the same conflict and asks again.

A try is an ordinary save. There is one writer for each file, and a vault with a writer does not wait. The check whether another program changed the file is the same, so trying again never replaces such a file. A discard stops a try as it stops any other save, and nothing is tried after it.

**The push to the cloud** that was to follow the failed save comes with the one that works. Nobody asked for it just then, so it does not open the conflict screen over other work. The conflict waits as one from a background sync does.

**Nothing takes longer because of it.** A lock does not wait for a try. A vault behind the lock leaves memory with the first try that works, where it used to stay until somebody came back. A try can hang, for example on a network folder that is gone. The ways out that the failure opened stay open meanwhile: discarding the changes, and quitting. Quitting is refused once, with what it costs and with the name of every vault it goes for. Whoever asks again may quit. That mark ends when everything is saved, with every new change and with every other vault that fails: none of them was in the warning.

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
| another program changed the file | the same save never works |
| the vault has grown larger than 250 MB | the same save never works |
| an older KeePass format that FerrisPass only reads | the same save never works |

"FerrisPass keeps trying while it is running" stands only where that can help. Elsewhere stands what to do. Where the same save never works there is no "Save again" either. Command-S still tries: the file may be the old one again. Behind the lock nobody can look up a change or delete an entry, so for these three the only way out there is to discard the changes. The screen says so, and that button is the main one.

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
| `a_vault_has_one_save_at_a_time`, `a_file_changed_elsewhere_is_never_written_over`, `nothing_is_tried_after_a_discard` | what a try must not do |
| `a_running_try_leaves_the_ways_out_open`, `quitting_asks_again_after_every_new_failure`, `the_warning_before_quitting_ends_when_everything_is_saved`, `an_edit_during_the_try_that_works_starts_afresh`, `an_edit_while_a_merge_is_written_starts_afresh`, `a_first_save_beside_a_failed_one_only_has_to_end` | discarding and quitting |
| `a_file_that_waits_for_its_confirmation_is_not_written_again`, `a_merge_that_waits_for_its_confirmation_is_not_written_again` | a file that is only not confirmed |
| `a_merge_whose_save_failed_is_what_the_next_try_writes`, `an_unsaved_merge_stays_unless_the_vault_was_changed` | a merge whose save failed |
| `the_buttons_behind_the_lock_stay_in_place_while_a_try_runs`, `the_screen_behind_the_lock_stays_the_same_while_a_try_runs`, `the_vault_that_is_named_is_the_one_that_is_explained`, `text_and_buttons_behind_the_lock_are_about_the_same_vault`, `a_discard_cannot_be_confirmed_while_a_try_publishes` | the screen behind the lock |
| `the_push_of_a_failed_save_comes_with_the_one_that_works` | the push, and that it asks nothing |
| `each_failed_save_has_its_name`, `only_a_failure_that_can_pass_gets_a_promise`, `a_locked_vault_gets_no_advice_that_needs_it_unlocked`, `the_lock_screen_names_the_reason_of_the_save_that_failed` | the reasons and their sentences |

## Limits

- Notes are a field of one line in the old window. Editing notes with more than one line there still joins the lines; leaving them alone no longer does.
- A file that another program changed is not merged. The person has to note the change, discard it and unlock the vault again.
- Moving an entry counts as a change of the whole entry when two devices are merged, here and in KeePassXC. An older edit from the other device then loses to the later move and is kept as an earlier version of the entry. The library refuses a merge in which only the time of the move has changed, so this has to be solved there.
- While macOS has not confirmed a written file, the warning before quitting says that the changes are not in the file. They are there, only not for certain.
- For a failure without a better name, the hover text in the old window's status bar still has the technical text in English.
- A save that hangs on its first try holds up quitting, as before; only a repeated one does not.
