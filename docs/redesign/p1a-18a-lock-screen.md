# The lock screen

The unlock screen of the main window is new: Ferris asleep on the treasure chest, "FerrisPass is locked", the vault's name, and one button for the way that unlocks it right now. The master password is the quiet second way. What the screen does is what it did before: when Touch ID starts, what counts as an answer to a cost question, what is stored and what is wiped have not changed. The screen still shows one vault.

## What shows when

`ui::vm::lock` decides it from plain facts (`Facts`), so the rules are tested without a window. `src/ui/legacy/screens/unlock.rs` draws the result, and `src/ui/legacy/shell/lock_screen.rs` gathers the facts and moves the caret.

| State | What stands below the vault's name |
|---|---|
| Touch ID set up and in reach | "Unlock with Touch ID", and "Unlock with master password" as the quiet second way |
| Touch ID set up, out of reach, Mac password allowed in Settings | "Unlock with Mac password", one line that says Touch ID is out of reach, and the second way |
| Touch ID set up, out of reach, Mac password not allowed | the password field with the caret in it, and the same line |
| No sensor, or a vault without Touch ID | the password field with the caret in it, and "Unlock with a key file" as the quiet second way |
| Touch ID gave a password that no longer fits | the same with the sentence that says so; Touch ID is not offered again, since it would give the same password |
| macOS asks | "Confirm with Touch ID.", and neither a button nor a field |
| The vault opens | "Unlocking...", and neither a button nor a field |
| A cost that needs an answer | how long it takes, what is allowed, the settings; the button says "Allow and ..." |
| The file is gone, is no vault, is in a format FerrisPass does not read, or is beyond its limits | "Choose another vault" and one sentence, and no field: nothing that is typed opens it. The field comes back when the file does, or when it has changed |

Below the field stands one quiet way, never two. Where Touch ID or the Mac password is offered, that is the one, and the key file is not mentioned. Its field shows by itself when a key file lies next to the vault, when Touch ID uses one, or when the one in use does not work.

The figure, the title and the name keep their place in all of them, for a given window and text size. The place follows from the height of the window alone (`place_in` in `screens/unlock.rs`): the resting content stands in the middle where the largest state still fits below, else as much higher as that state needs. In a window so low that this leaves less than 16 points above the figure, the figure gives way first, down to two thirds of its width. What a state adds grows downwards. The largest state is 431 points high in the fonts of the app, a third wrong password with Caps Lock on, and with that every state fits into the smallest window, 860 by 560, in both languages and at both text sizes. Should one ever need more, it takes the space above the figure, then the content scrolls, and the field that gets the focus is scrolled into view.

The content is 440 points wide, the button 320 and the field 360. Under a cost question the field is 440, because its button says "Allow and unlock". The strip at the bottom holds what is not about getting in: the way out at the left, and Touch ID for this vault at the right, as the switch that stores the password for it or as "Forget Touch ID". The way out does what Esc does and says where it leads: "Back" to a vault that is still open, "Choose another vault" otherwise. When the vault can't be opened, that is the button in the middle, and the strip has none.

**Return** presses the copper button, which shows ⏎: it asks for Touch ID or the Mac password while that is the way in, and sends the password while the field is there. On a button that has the focus it presses that button. The switch for Touch ID is not one of them: Space turns it, and Return next to it sends the password, so typing, turning it on and pressing Return opens the vault and stores the password.

**The caret** goes into the password field once each time the field comes up, as soon as the window is in front. It does not wait for the look at the disk that finds out whether the file is there. After a wrong password it is back in the field, however the password was sent. It does not go there after a dialog of macOS that gave no answer: what is typed next was meant for that dialog. Return brings it then.

**The focus** moves on with what stands on the screen. When a control goes away that had it, such as the button for Touch ID, the focus goes to the shell or into the field, so Return and Esc work after every dialog, and Cmd+F and Cmd+L as soon as the vault is open. A click on the switch or on the eye in the field leaves the caret where it was. The eye is the design system's own button, because the one of GPUI Kit is 12 points and has no name for VoiceOver.

## What went wrong

A vault that does not open leaves an `UnlockFailure` (`src/app/unlock/failure.rs`), which says what happened and carries no path, no text of a library and nothing of what was typed. The words are `failure_sentence` in `ui::vm::lock`: one sentence in `locales/lock.yml` per case, next to the field, never a toast. The KeePass library reports a missing key file and a missing vault with the same error, so `UnlockFailure::of` looks at the disk to tell them apart.

- A wrong password turns the field's edge carmine, shows the sentence and shakes the field once. From the third one on, a second sentence says that the password cannot be reset. The count ends when the vault, or the visit to the screen, changes.
- Only a typed password shakes the field. A damaged file and a password that Touch ID gave do not.
- A sentence about the vault's file stays until the file has changed.
- A Touch ID prompt that the user cancels or macOS withdraws leaves no error.
- When "Forget Touch ID" cannot delete the password, the screen says that it is still in the keychain.
- Caps Lock is named below the field while the field has the focus.

Two notices still come as notifications, because the screen they are about is gone or the sentence belongs to no attempt: Touch ID could not be enabled (the vault is open by then), and macOS refused secure input for the field.

When the keychain refuses to store or to delete the password, the reason goes to stderr as one line, with the status code of macOS and without the vault's name or path (`biometric::note_failure`). The screen keeps its plain sentence.

## Ferris

`Ferris` in `src/ui/ds/components/ferris.rs` draws the figure from 19 one-colored sprites under `assets/brand/ferris/`. Each is a mask that is filled with a token: `brand.ferris.*`, and `text.secondary` for the Zzz. No sprite holds a color, so the figure follows all four modes. It has an asleep and an awake frame, and takes a width, 120 points on the lock screen and less in a low window.

- **Breathing.** A breath takes 4.8 s and lifts the body by about one point; the Zzz come and go with it. The figure takes a step 10 times a second (`motion::TIMER_FERRIS_HZ`), only while its window is in front and nothing lies over the screen. The step is a timer that drawing the figure starts, so a window that macOS does not draw asks for no further one. With Reduce Motion the figure is a still picture.
- **Waking up.** 320 ms, once per unlock, on the timeline of the drawing's own notes. It begins where the figure stood and with the breath that was drawn last (`BreathPhase`): the Zzz fade from the opacity they had, and those that did not show stay hidden. The vault is there in the first frame and takes clicks and keys; the lock screen fades on top of it and takes neither. The text goes in the first 80 ms, since it says "locked". The background goes from 80 to 320 ms. Ferris stays solid until 240 ms and goes in the last 80, because his sprites lie on top of each other and would show through one another.
- **When he does not.** After Return in the password field the vault stands there in the same frame, without a fade and without Ferris. With Reduce Motion he is awake at once and the screen fades as a whole in 120 ms. A window that is not in front, or that has a dialog over it, shows the vault right away.
- **For assistive technology** he does not exist: no id, no role, no name. Every state he shows also stands on the screen as text.

`WakeUp` holds the timing of the exit, so the locked panel can use the same figure and the same wake-up.

## New parts of the design system

- `CapsuleField`: a field 44 points high in the shape of the large button, with the button that sends it inside. It frames an input the caller brings.
- `field_note`: the sentence below a field, as an error, something to look out for, or a hint.
- `ButtonSize::Capsule32` for the button inside the capsule field, and `Button::icon` for a glyph before the label.
- `motion::Shake`: three swings that die down in 320 ms, none with Reduce Motion. It is the one motion that answers a key press.
- `Switch::track_focus`, so a caller can tell whether the switch has the focus.
- `SecretInput` takes a name, can leave its frame to `CapsuleField`, and `SecretInput::made_masked` tells it that a field was masked before its first drawing.

## What the tests show

- `ui::vm::lock`: which way is the one button for every mix of enrollment, sensor and setting; that nothing is offered while macOS asks; that each failure has its own sentence or a place on the screen; that the limits named are the limits enforced.
- `src/ui/legacy/shell/lock_screen_tests.rs` runs the real shell in a window: caret and focus after every way on and off the screen, Return, wrong passwords, a file that goes missing and comes back, a file that is no vault, the key file next to the vault, Caps Lock, and the exit.
- `the_figure_keeps_its_place_in_every_state_and_window` in the same file goes through 13 states in 1120 by 760, 960 by 700 and 860 by 560 points, in both languages and at both text sizes. The font of the tests is wider than the app's, so the test allows 32 to 64 points for three cases with a third wrong password and nothing for the others. In the app's fonts the pictures show the figure in one place per window and text size, and no state that scrolls.
- `ui::ds::components::ferris`: colors in all four modes, the frames, the timeline, at most twelve drawings a second, none in the background, none with Reduce Motion, no accessibility node.

Each of these rules was taken out once, and its test failed:

| Rule taken out | Test that failed | Red output |
|---|---|---|
| the caret stays out after a dialog of macOS | `the_caret_stays_out_after_a_dialog_of_macos` | `typed for the dialog, not for the field`, `left: 1` |
| Return presses the copper button | `return_asks_for_touch_id_while_that_is_the_button` | `left: 0`, `right: 1`: Return asks |
| the way out says where it leads | `the_way_out_says_where_it_leads` | |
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

## Limits

- The pictures were drawn without a screen. How the wake-up and the breath feel, and how VoiceOver reads the screen, still has to be checked in the app.
- The screen shows neither why nor when the vault was locked, and offers no way to unlock several vaults at once.
