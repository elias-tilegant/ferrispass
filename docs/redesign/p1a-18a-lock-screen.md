# The lock screen

The unlock screen of the main window is new: Ferris asleep on the treasure chest, "FerrisPass is locked", the vault's name, and one button for the way that unlocks it right now. The master password is the quiet second way. When Touch ID starts and what is stored have not changed. One rule is stricter than before: a key no longer allows a cost that nobody can have read. The screen still shows one vault.

## What shows when

`ui::vm::lock` decides it from plain facts (`Facts`), so the rules are tested without a window. `src/ui/legacy/screens/unlock.rs` draws the result, and `src/ui/legacy/shell/lock_screen.rs` gathers the facts and moves the caret.

| State | What stands below the vault's name |
|---|---|
| Touch ID set up and in reach | "Unlock with Touch ID", and "Unlock with master password" as the quiet second way |
| Touch ID set up, out of reach, Mac password allowed in Settings | "Unlock with Mac password", one line that says Touch ID is out of reach, and the second way |
| Touch ID set up, out of reach, Mac password not allowed | the password field with the caret in it, and the same line |
| No sensor, or a vault without Touch ID | the password field with the caret in it, and "Choose key file…" as the quiet second way |
| Touch ID gave a password that no longer fits | the same with the sentence that says so; Touch ID is not offered again, since it would give the same password |
| macOS asks | "Confirm with Touch ID.", and neither a button nor a field |
| The vault opens | "Unlocking...", and neither a button nor a field |
| A cost that needs an answer | how long it takes, why, and that a change asks again, the settings; the button says "Allow and ..." |
| The file is gone, is no vault, is in a format FerrisPass does not read, or is beyond its limits | One sentence and "Choose another vault…", and no field: nothing that is typed opens it. For a file that is gone there is "Look again" as well. The field comes back when the file does, or when it has changed, and is empty then. A missing file does not take a field away in which something may be typed: the sentence stands below it |

Below the field stands one quiet way, never two. Where Touch ID or the Mac password is offered, that is the one, and the key file is not mentioned until somebody says something about it.

A key file changes that. Nobody types its path: "Choose key file…" opens the dialog of macOS at once, and a file that ends in `keyx` or `key` can also be dropped on the screen. From then on its name stands below the password, with "Choose another…" and "Unlock without a key file" below that. The same goes for a key file next to the vault and for the one Touch ID uses, without asking, since the password needs them too. The file that is named is the one that is used, whichever way the vault opens. What was said, a file or "without", is kept in one place, in `AppState`, together with the vault it is about, so an unlock from Quick Access goes by it too. A wrong password does not change it, and after "without" the way to a key file stays. It is forgotten once a vault is open, somebody chooses one from the list, or everything is locked: the next lock starts again with the one FerrisPass knows. If another vault takes the place without the list and does not open, what was said is not about that one, and it holds again when the first one comes back. The first start has the same lines from the same module, `ui::widgets::key_file`.

Of several files that are dropped together a vault comes first, and else the first one that is called a key file; the screen names that one before it is let go. A key file is a file: a folder is none, also when it is called "Personal.key", as some documents of Keynote are.

The answer of the dialog counts for the lock screen it was opened on. If the vault was opened, locked again or changed for another one in the meantime, it does nothing. "Unlock without a key file" and a file that is dropped close the dialog. So does whatever ends the question for a key file: the vault is being opened, macOS asks for a finger, or no password opens the file. While the window is only behind the dialog, or a page lies over the screen, it stays.

The dialog is a window of its own and can lie behind this one, so a second press brings it to the front (`src/platform/open_panel.rs`). Another process of macOS draws it, and nobody promises when AppKit calls it visible, so FerrisPass looks for it again whenever it is to come to the front or to close. One that cannot be found is still open as long as its answer is missing. No second one opens beside it, because its file would go nowhere and nobody would close it. If somebody sends the password before macOS has shown the dialog, FerrisPass looks for it for two seconds more and closes it once it is there. It stops when somebody asks for a key file again in that time: the two dialogs cannot be told apart, and the new one has to stay.

Over the name stands "FerrisPass is locked". While another vault is unlocked that would not be true, so it is "This vault is locked" then.

The name is the file's name without its ending. When another vault the app knows, a recent or an unlocked one, has the same name, the folder stands next to it, "Team in Customers North", with as many folders as it takes to tell the two apart (`shown_name`). The full path is in the tooltip either way.

The figure, the title and the name keep their place in all of them, for a given window and text size. The place follows from the height of the window alone (`place_in` in `screens/unlock.rs`): the resting content stands in the middle where the largest state still fits below, else as much higher as that state needs. In a window so low that this leaves less than 16 points above the figure, the figure gives way first, down to two thirds of its width. What a state adds grows downwards. The largest state is 431 points high in the fonts of the app, a third wrong password with Caps Lock on, and with that every state fits into the smallest window, 860 by 560, in both languages and at both text sizes. Should one ever need more, it takes the space above the figure, then the content scrolls, and the field that gets the focus is scrolled into view.

The content is 440 points wide, the button 320 and the field 360. Under a cost question both are 440, because their labels are longer: "Allow and use Mac password" leaves next to nothing at the sides of a button of 320 in German at the large text size. The strip at the bottom holds what is not about getting in: the way out at the left, and Touch ID for this vault at the right, as the switch that stores the password for it or as "Forget Touch ID". The way out does what Esc does and says where it leads: "Back" to a vault that is still open or to the screen where unsaved changes wait, "Choose another vault…" otherwise. When the vault can't be opened, that is the button in the middle, and the strip has none.

**After a lock** this screen shows the vault that was on the screen, open or waiting for its password, whoever locked it. A second lock leaves the screen as it is and empties the fields. Touch ID does not start by itself then, and waits for the button or for Return. A key file next to the vault is looked for once the screen is up, so its name can come a moment later. See [p2-07c-ferris-moments.md](p2-07c-ferris-moments.md).

**Return** presses the copper button, which shows ⏎: it asks for Touch ID or the Mac password while that is the way in, and sends the password while the field is there. On a button that has the focus it presses that button. The switch for Touch ID is not one of them: Space turns it, and Return next to it sends the password, so typing, turning it on and pressing Return opens the vault and stores the password.

**A cost question** comes up by itself, as soon as the vault's file has been read, and that can be in the middle of a password. A key answers it once it has stood on the screen for a second (`CostOnScreen` in `ui::vm::lock`), and in a field not at all the first time when the question came up over something typed: that Return is about the password. A key that is turned away changes nothing on the screen, keeps the password in the field and begins the second anew, so holding Return down allows nothing either. The second also begins anew when the window comes back to the front and when a dialog of the app goes. A click answers at once: the question takes the place of the button, so a click meant for the old one misses.

**The caret** goes into the password field once each time the field comes up, as soon as the window is in front. It does not wait for the look at the disk that finds out whether the file is there. After a wrong password it is back in the field, however the password was sent. It does not go there after a dialog of macOS that gave no answer: what is typed next was meant for that dialog. Return brings it then.

**The focus** moves on with what stands on the screen. When a control goes away that had it, such as the button for Touch ID, the focus goes to the shell or into the field, so Return and Esc work after every dialog, and Cmd+F and Cmd+L as soon as the vault is open. That also holds for what changes while the window is behind another one, such as a lid that is opened or closed. Under a dialog of the app the focus leaves the field, so nothing typed there ends up in the password, and the caret is back when the dialog goes. Choosing the vault that is on the screen already begins anew, as choosing another one does. A click on the switch or on the eye in the field leaves the caret where it was. The eye is the design system's own button, because the one of GPUI Kit is 12 points and has no name for VoiceOver.

## What went wrong

A vault that does not open leaves an `UnlockFailure` (`src/app/unlock/failure.rs`), which says what happened and carries no path, no text of a library and nothing of what was typed. The words are `failure_sentence` in `ui::vm::lock`: one sentence in `locales/lock.yml` per case, next to the field, never a toast. A key file that cannot be read has an error of its own (`with_key_file` in `src/keepass/repository.rs`), so nothing has to look at the disk again to tell it from a missing vault.

- A wrong password turns the field's edge carmine, shows the sentence and shakes the field once. From the third one on, a second sentence says that the password cannot be reset. The count ends when the vault, or the visit to the screen, changes.
- Only a typed password shakes the field, and only while the window is in front. A damaged file and a password that Touch ID gave do not.
- A key file that can't be read is said below its name, and the password field shows nothing of it. That is also what a folder is, a pipe, which would never end, and a file of more than 250 MB.
- A sentence about the vault's file stays until the file has changed. When no password opens that file, the password field is emptied before it goes.
- A Touch ID prompt that the user cancels or macOS withdraws leaves no error.
- That the changes behind the lock were saved while the password was checked is good news, so it stands there as a hint and the field keeps its edge.
- When "Forget Touch ID" cannot delete the password, the screen says that it is still in the keychain.
- Caps Lock is named below the field while the field has the focus.
- That macOS refused secure input stands there too, for as long as the field has the focus and is open to other programs.
- The answer to something else that was done here, such as a file that is no vault, takes the place of what the last attempt said. If the vault is open by then, as when Touch ID could not be enabled, the main window says it in the head of its list.

What came by itself lies on a slip of paper at the foot of the screen, the same as under the sheet of the main window (`p2-07d-main-window.md`).

When the keychain refuses to store or to delete the password, the reason goes to stderr as one line, with the status code of macOS and without the vault's name or path (`biometric::note_failure`). The screen keeps its plain sentence.

## Ferris

`Ferris` in `src/ui/ds/components/ferris.rs` draws the figure from one-colored sprites under `assets/brand/ferris/`. Each is a mask that is filled with a token: `brand.ferris.*`, and `text.secondary` for the Zzz. No sprite holds a color, so the figure follows all four modes. It has an asleep and an awake frame, and takes a width, 120 points on the lock screen and less in a low window.

- **Breathing.** A breath takes 4.8 s and lifts the body by about one point; the Zzz come and go with it. The figure takes a step 10 times a second (`motion::TIMER_FERRIS_HZ`), only while its window is in front and nothing lies over the screen. The step is a timer that drawing the figure starts, so a window that macOS does not draw asks for no further one. With Reduce Motion the figure is a still picture.
- **Waking up.** 320 ms, once per unlock, on the timeline of the drawing's own notes. It begins where the figure stood and with the breath that was drawn last (`BreathPhase`): the Zzz fade from the opacity they had, and those that did not show stay hidden. The vault is there in the first frame and takes clicks and keys; the lock screen fades on top of it and takes neither. The text goes in the first 80 ms, since it says "locked". The background goes from 80 to 320 ms. Ferris stays solid until 240 ms and goes in the last 80, because his sprites lie on top of each other and would show through one another.
- **Falling asleep.** After a click on the lock button he rides the lid of the chest down and falls asleep, in 640 ms and on top of a screen that is complete and in use from its first frame. After any other lock he is asleep at once. See [p2-07c-ferris-moments.md](p2-07c-ferris-moments.md).
- **When he does not wake up.** After Return in the password field the vault stands there in the same frame, without a fade and without Ferris. With Reduce Motion he is awake at once and the screen fades as a whole in 120 ms. A window that is not in front, or that has a dialog over it, shows the vault right away.
- **For assistive technology** he does not exist: no id, no role, no name. Every state he shows also stands on the screen as text.

`WakeUp` holds the timing of the exit, so the locked panel can use the same figure and the same wake-up.

## New parts of the design system

- `CapsuleField`: a field 44 points high in the shape of the large button, with the button that sends it inside. It frames an input the caller brings.
- `field_note`: the sentence below a field, as an error, something to look out for, or a hint.
- `field_with_notes`: a field and its sentences. They stand below it and come before it for VoiceOver: the field has two buttons inside, and after it the sentences would be read behind both.
- `ButtonSize::Capsule32` for the button inside the capsule field, and `Button::icon` for a glyph before the label.
- `motion::Shake`: three swings that die down in 320 ms, none with Reduce Motion. It is the one motion that answers a key press.
- `Switch::track_focus`, so a caller can tell whether the switch has the focus.
- `SecretInput` takes a name, can leave its frame to `CapsuleField`, and `SecretInput::made_masked` tells it that a field was masked before its first drawing.

## What the tests show

- `ui::vm::lock`: which way is the one button for every mix of enrollment, sensor and setting; that nothing is offered while macOS asks; that each failure has its own sentence or a place on the screen; that the limits named are the limits enforced.
- `src/ui/legacy/shell/lock_screen_tests.rs` runs the real shell in a window: caret and focus after every way on and off the screen, Return, a cost question that comes up while someone types, wrong passwords, a file that goes missing and comes back, a file that is no vault, the key file next to the vault, Caps Lock, and the exit.
- `the_figure_keeps_its_place_in_every_state_and_window` in the same file goes through 13 states in 1120 by 760, 960 by 700 and 860 by 560 points, in both languages and at both text sizes. The font of the tests is wider than the app's, so the test allows 32 to 64 points for three cases with a third wrong password and nothing for the others. In the app's fonts the pictures show the figure in one place per window and text size, and no state that scrolls.
- `ui::ds::components::ferris`: colors in all four modes, the frames, the timeline, at most twelve drawings a second, none in the background, none with Reduce Motion, no accessibility node.

Each of these rules was taken out once, and its test failed:

| Rule taken out | Test that failed | Red output |
|---|---|---|
| the caret stays out after a dialog of macOS | `the_caret_stays_out_after_a_dialog_of_macos` | `typed for the dialog, not for the field`, `left: 1` |
| Return presses the copper button | `return_asks_for_touch_id_while_that_is_the_button` | `left: 0`, `right: 1`: Return asks |
| the way out says where it leads | `the_way_out_says_where_it_leads` | failed |
| nothing is offered while macOS asks | `the_unlock_form_pauses_both_fields_until_system_cancel` and two more | `left: false`, `right: true` |
| the password is masked before its first drawing | `the_unlock_form_releases_focus_even_when_the_window_is_inactive` | the field came out unmasked |
| a late answer says nothing about the next vault | `a_wrong_password_says_nothing_about_the_next_vault` | `visit.shake.is_none()` |
| a password left in the keychain is reported | `a_password_that_stays_in_the_keychain_is_said_on_the_screen` | `left: None` |
| Ferris rests in the background | `nothing_is_drawn_while_the_window_is_in_the_background`, `the_lock_screen_draws_nothing_in_the_background` | `drawings in the background`, `left: 100` |
| Ferris rests with Reduce Motion | `ferris_is_a_still_picture_with_reduce_motion` | `left: 99` |
| ten steps a second | `ferris_breathes_with_at_most_twelve_drawings_a_second` | `199 drawings in 10 s` |
| no shake with Reduce Motion | `nothing_shakes_with_reduce_motion`, `with_reduce_motion_a_wrong_password_is_text_alone` | `left: Some(Shake ...)` |
| no wake-up in a window that is not in front | `ferris_does_not_wake_up_in_a_window_that_is_not_in_front` | failed in its child run |
| nothing to wait for after a key press | `after_a_key_press_there_is_nothing_to_wait_for` | `left: Some(WakeUp ...)` |
| Ferris has no accessibility node | `ferris_is_hidden_from_assistive_technology` | `left: (Some(Name("ferris")), Some(Image))` |
| the focus moves on when the controls change | `after_a_cancelled_dialog_return_and_escape_work` and four more | `Return asks once more, by key: false` |
| the focus left by the vault before is not kept | `another_vault_begins_with_its_own_way_in` | `left: MasterPassword`, `right: TouchId` |
| Return next to the switch sends the password | `return_sends_the_password_after_the_switch_was_turned_on` | failed in its child run |
| a click on the switch leaves the caret in the field | `a_click_next_to_the_field_leaves_the_caret_in_it` | `lock.password_has_focus(cx)` |
| the caret goes into the field each time it comes up | `forgetting_touch_id_puts_the_caret_into_the_field` and seven more | `by key: false` |
| the caret is back after a wrong password | `a_wrong_password_sent_with_a_click_leaves_the_caret_in_the_field` and two more | `ready for the next try` |
| the caret goes there once | `the_caret_does_not_come_back_by_itself` | `the caret took the focus` |
| the caret does not wait for the disk | `the_caret_does_not_wait_for_the_disk` and three more | `lock.password_has_focus(cx)` |
| no caret in a window that is behind another | `no_caret_goes_into_a_window_in_the_background` | `behind another window` |
| a folder that cannot be read says nothing about the file | `a_place_that_cannot_be_read_is_not_a_missing_file` | `Unusable { why: "The file team is no longer where it was." .. }` |
| no field for a file that is no vault | `a_file_that_is_no_vault_leaves_no_field_until_it_has_changed` and two more | `fp-capsule-field` was there |
| a saved password that no longer fits is named as one | `a_saved_password_that_no_longer_fits_leads_to_the_field` | `left: Some("That password doesn't match ..")` |
| Touch ID is not offered again after it | the same | `the same password again`, `left: Some(TouchId)` |
| one quiet way below the field | `one_quiet_way_stands_below_the_field` | `left: Offered`, `right: Hidden` |
| the screen says that the vault opens as soon as Touch ID has answered | `after_the_finger_the_screen_says_that_the_vault_opens` | failed in its child run |
| the last answer decides whether Ferris wakes up | `what_opened_the_vault_is_the_last_answer` | failed in its child run |
| the figure's place follows from the largest state | `the_figure_keeps_its_place_in_every_state_and_window` | `moves the figure: English (Standard, (860.0, 560.0)) LidClosed` |
| the figure is smaller in a low window | the same | `does not fit: English (Large, (860.0, 560.0)) ThirdWrong`, `scrolls: 25.1` |
| a field with the focus is scrolled into view | `the_key_file_field_comes_into_view_with_the_focus` | `cut at the edge: 16.5` |
| Ferris wakes up where he slept | `ferris_wakes_up_where_he_slept` | failed in its child run |
| he wakes up out of the breath that shows | `a_breathing_figure_notes_its_phase` | `from: 0.0`, `from: 0.1875` |
| a hidden Z stays hidden | `waking_up_begins_with_the_breath_that_was_drawn_last` | `FirstZ at 0.02` |
| he is awake at once with Reduce Motion | `with_reduce_motion_ferris_is_awake_at_once` | `left: Waking { elapsed: 0ns .. }` |
| Ferris rests under a dialog | `ferris_rests_under_a_dialog_of_the_app` | `left: 20`, `right: 0` |
| no wake-up under a dialog | `ferris_does_not_wake_up_under_a_dialog_of_the_app` | failed in its child run |
| the reason of the keychain is written down | `why_the_password_was_not_stored_is_written_down` | failed in its child run |
| a key answers a cost question only after a second | `a_key_answers_the_cost_question_once_it_has_stood_for_a_second`, `return_does_not_allow_a_cost_that_nobody_has_read` | failed |
| the Return after a password is no answer to it | `the_return_after_a_password_is_no_answer_to_a_question_that_came_up_meanwhile`, `the_return_after_a_password_does_not_allow_a_cost` | failed |
| a click answers it at once | `a_click_allows_a_cost_at_once` | failed |
| no password waits in a field that went away | `no_password_waits_behind_a_vault_that_none_opens` | failed |
| a missing file is said next to a field that stays | `a_missing_file_is_said_next_to_a_field_that_stays` | failed |
| the screen names no key file of another vault | `the_key_file_of_one_vault_is_not_named_for_the_next` | failed |
| the focus follows a lid that moved in the background | `the_caret_follows_the_lid` | failed |
| the vault on the screen can be chosen again | `the_vault_on_the_screen_can_be_chosen_again` | failed |
| nothing typed over a dialog reaches the field | `no_key_reaches_the_field_under_a_dialog_of_the_app` | failed |
| no shake in a window that is not in front | `no_field_shakes_in_the_background` | failed |
| a key file that can't be read is said at its name | `a_key_file_that_cannot_be_read_is_said_below_its_name`, `a_key_file_that_cannot_be_read_is_said_at_its_name` | failed |
| a dialog that is answered late changes nothing | `a_late_answer_gets_nowhere` | failed |
| only a file that ends is a key file | `only_a_file_that_ends_is_a_key_file`, `a_folder_beside_the_vault_is_not_its_key_file` | failed |
| the way to a key file stays after "without" | `the_way_to_a_key_file_stays_for_whoever_has_said_without`, `without_a_key_file_there_is_a_way_back_to_one` | failed |
| a second press brings the dialog back | `a_second_press_brings_the_dialog_back`, `a_dialog_that_comes_late_is_found` | failed |
| no second dialog beside one that cannot be found | `a_dialog_that_cannot_be_found_gets_no_second_one` | failed |
| what is said meanwhile ends the dialog | `what_is_said_meanwhile_ends_the_dialog` | failed |
| a dialog that macOS has not shown yet closes once it is there | `a_dialog_that_is_not_there_yet_closes_once_it_comes` | failed |
| and never a newer one in its place | `nobody_closes_a_newer_dialog_for_an_older_one` | failed |
| the dialog closes once the screen takes no key file | `an_answer_while_the_vault_opens_does_nothing`, `a_closed_dialog_puts_no_caret_into_a_hidden_field`, `a_key_file_is_for_a_page_that_asks_for_a_password` | failed |
| and stays as long as it takes one | `the_dialog_stays_while_the_screen_takes_a_key_file` | failed |
| what was said about a key file is about one vault | `what_was_said_is_about_one_vault` | failed |
| Quick Access goes by what was said here | `the_key_file_from_the_lock_screen_counts_here` | failed |
| the sentences come before the field for VoiceOver | `a_note_below_a_field_is_read_before_it` | failed |
| vaults with the same name show their folder | `a_vault_with_the_name_of_another_says_where_it_is`, `a_vault_with_the_name_of_another_shows_its_folder` | failed |

## Limits

- The pictures were drawn without a screen. How the wake-up and the breath feel, and how VoiceOver reads the screen, still has to be checked in the app.
- The screen says neither why nor when the vault was locked, and offers no way to unlock several vaults at once.
