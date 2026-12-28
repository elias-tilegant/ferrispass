# Locking without a window

An open vault locks, and everything secret goes with it, whether or not there is a main window. Before this, the idle check, the watch on the Mac's lock screen, the settings and the launch files all belonged to the main window's view. That worked because closing the window only hides it. Nothing people see has changed: Command-W still hides the window and locks.

Not in this step: closing the window for real, syncing in the background and Auto-Type without the window's view, and the sweeps for old launch files at the start.

## The settings belong to the app

`SettingsStore` (`src/app/services/settings.rs`) holds the settings for the whole app. It reads `settings.json` once, on first use. The main window, the quick access panel, the menu bar item and the lock all ask it, so the user's own clear time, cleanup time, idle times and the choice for the Mac password count without a main window too. Before, the panel fell back to the defaults there.

| Call | What it does |
|---|---|
| `get` | the settings as they are now |
| `update` | takes a change, writes it in the background, says `Changed` with the settings from before |
| `remember_window` | stores the window's place at once, since the app may be quitting |
| `note_notch_hint_shown` | sets the one field for the menu bar reminder |
| `flush` | writes what is not on disk yet, at once, since the app is ending |

`update` takes a function that changes a field, not a whole copy of the settings. The settings screen used to send back the copy it was drawn with.

**One writer.** Every write takes one lock and only then looks at what to write: the newest settings that are not on disk yet. A write that had to wait therefore writes what is new by then, and a second write that finds nothing left does nothing. The window's place takes the same way and carries along a change that is still queued. If a write fails, its settings stay due and go with the next write, and the main window says that they could not be saved, as before.

**The end of the app.** A change made right before the app ends would be lost, because the task that writes it gets no turn any more. So `flush` runs when the app quits, whichever way, and before the restart into an update. It goes through the same writer: it waits for a write under way, and a write that failed is tried once more.

**A file that cannot be read stays.** If `settings.json` is there but cannot be read when FerrisPass starts, because of its permissions or because it is not UTF-8, the app runs on the defaults, as before. Those are not what the user chose, so until they change a setting the window's place and the reminder each write their one field into the file, if it can be read by then, and nothing else. A write of all settings fails while the file cannot be read, and the main window says so. A file that can be read but is not valid JSON counts as the defaults and is replaced by the next write, as before.

Changes made to `settings.json` by hand while FerrisPass runs are overwritten by the next change in the app. The reminder about the menu bar is the exception it was: a file that already says it was shown keeps that.

## The lock service

`src/app/services/lock.rs` is there from the start of the app to its end. `lock_all(reason, cx)` is the one way to lock. Before anything closes, the main window's view, if there is one, notes which vault is on the screen and says whether an entry is unsaved (`before_lock`), since nobody can tell afterwards. A lock that begins in that view, by its button, Command-L or Escape, looks at both itself. Then the lock works in this order:

1. Secure event input goes off for every holder.
2. The Auto-Type token changes, so a typer in the background stops.
3. The quick access panel closes and forgets its search.
4. The vaults close. One with a save still open is set aside until the save is through, as before.
5. FerrisPass's own copy goes from the clipboard, if nothing newer is there.
6. The launch files are deleted.
7. The views hear `Locked` and clear what is their own.

The first six steps are done when `lock_all` returns and wait for no observer. A handler that belongs to a window never runs once that window is gone, also when it goes in the same update as the lock. The views hear `Locked` at the end of that update. Until then their fields still hold what was typed, so a command that runs in the same update must not go by them: the question about an unsaved entry is only asked while a vault is open.

Steps 5 and 6 are `wipe`. The Quit command and the restart into an update use the same function, and so does the service itself whenever another vault comes to the front or the open one closes in any other way. It also runs when the app quits without the command: Quit in the Dock, logging out, shutting down. Before, the files for SAP GUI stayed on disk then, with the password in them, until the next start. The settings are written after that, so that a slow disk cannot hold up the wipe.

### Reasons

`Locked` says why: `Click`, `Key`, `Menu`, `WindowClosed`, `UnlockCancelled`, `Idle` or `Session`. It also says whether the lock threw away an entry that was not saved. Only `Idle` and `Session` can, since nobody was asked; they ask the editor before the vault closes, because a move to another group can only be told while the vault is open. The main window then shows the notice it always showed. A lock by hand still waits for an unsaved entry once: the main window's own button and Command-L ask there, "Lock everything" asks the main window if there is one. Command-L in the quick access panel is "Lock everything". It works as long as any vault is unlocked, also one behind the unlock screen of another, where the panel itself is locked. If the menu bar item has just locked because the idle time was over, "Lock everything" does not lock a second time. A vault that still waits for its save brings the main window forward either way.

"Lock Everything" in the menu of the app does the same, whatever is in front. macOS shows an item in gray when nobody listens for its action. GPUI asks the window in front, and on a Mac it finds none while that is a panel, so over quick access only what the app itself listens for can be chosen. The item therefore has an action for the menu alone, `LockFromTheMenu`, which the app listens for. Such a listener cannot be taken back, so while every vault is locked the item has another one, `NothingToLock`, for which nobody listens. The menus are put up again when the first vault opens and when the last one closes. A menu that stays open holds up the timer of the lock, so an overdue lock comes first here as well, as for the menu bar item and the Dock.

Both actions have Command-L in a context that no window has, so that the item shows it. The key goes to the window or the panel in front first. If that does not take it, macOS runs the item, and Command-L locks from there too: from "What's New", which has no such key, and most likely from a dialog of macOS for opening or saving a file. That is wanted. A shortcut field that waits for its keys takes every key, so Command-L does not lock there.

### What runs when

| | Runs | How |
|---|---|---|
| Idle check | while a vault is unlocked, in front or behind another vault's unlock screen, or a master password is on the pages of the first start or typed on the unlock screen, and one of the two idle times is set | every 5 seconds |
| Watch on the Mac's lock screen, sleep and user switches | while there is anything a lock takes away | waits for macOS, no timer |

Each exists once for the app. The idle check ends with the lock and starts again with the next vault. The watch ends with the lock too, unless the main window shows the lock screen of a vault afterwards: a password can be typed there. With no vault on the screen and no sign-in to SharePoint, nothing runs.

The watch also runs over an unlock screen and while a vault is being unlocked. Without it, a Mac locked during those seconds would find the vault open behind the lock screen, and a password typed but not sent would stay in its field. The old watch ran all the time and covered this. A sign-in to SharePoint counts too: a lock ends it, with or without a vault.

macOS also reports when the Mac wakes up, sometimes seconds after the user is back. Such a report locks as well, in case the app missed the lock before it, but only when it finds something that lock would have closed:

| What there is | What a wake-up does |
|---|---|
| a vault that is unlocked, in front or behind another vault's unlock screen | locks, unless every open vault comes from an unlock that was started in the last 5 seconds |
| a vault that is being opened, with the password or with the one Touch ID gave | ends that, unless it was started in the last 5 seconds: then someone who is back has just done so |
| a vault that is locked and waits for its last save | tries the save again, unless the quick access panel is open |
| a master password on the pages of the first start or typed on the lock screen, with everything else locked | wipes it, unless somebody typed at it or started an unlock in the last 5 seconds, or the quick access panel is open. A caret that blinks in the field is nobody who types |
| nothing decrypted: a password being typed into the panel, a Touch ID prompt nobody has answered, a sign-in to SharePoint, or nothing at all | nothing, but text typed into the panel more than 30 seconds before is wiped |

An unlock starts when the password is sent or the Touch ID prompt goes up, not when the vault is open. An unlock from before the Mac slept is therefore locked by the report, also if its vault opens only after the Mac woke up. An unlock that takes longer than 5 seconds has no such time left when it is done, so a late report then locks the vault again.

Both times are measured with the time of day, `wall_clock` in `src/app/time.rs`. `Instant` stands still on macOS while the Mac sleeps, so an unlock from the evening would still be seconds old in the morning. If that clock is set back, the 5 seconds count as over.

A lock takes the panel away, and the next keys would go to the app in front. That is why an open panel comes before the save, which the main window offers to try again by hand. A real lock from macOS has none of these exceptions. It closes the panel whenever that offers a vault, because the vault is then on the unlock screen and the watch runs. With no vault to offer, the panel only says so. It has no field and takes no text, nothing watches, and it can stay open.

### Launch files

`src/app/services/launches.rs` keeps the files for SAP GUI, from the main window and from the panel. Each file has a task that owns it and deletes it after the cleanup time from the settings. The next sign-in takes finished tasks off the list; one that still waits stays on it, since its file would go with it.

### Passwords and keys during a lock

Deriving the key can take seconds and cannot be stopped in the middle, so whatever is not needed for it goes before or at the lock:

- `KeePassRepository::open` drops the password as soon as it is hashed, before the derivation. The app and `ferrispass-cli` both hand it over for that.
- The copy for "Enable Touch ID" belongs to the main window's view, with the number of the attempt. The lock clears it with the rest of the form.
- A merge copies the open vault only once the remote file is decrypted. The check that refuses a merge after an edit still goes by the state from before.

What stays is under Limits.

### Windows nobody can see

GPUI draws a window when the display asks for a frame. The display asks for none while other windows cover all of it, or it is in the Dock or on another Space. macOS goes on showing the picture from before that, in Mission Control, in the Dock, to a program that records the screen, and for a moment when the window comes back. On a Mac a vault had locked by itself after a minute in the Dock, and a capture of the window still showed its entries.

So FerrisPass asks for that frame itself (`src/platform/last_picture.rs`): when something locks, when an open vault leaves the screen in another way, when a shown password has had its time, and when a window goes out of sight or is no longer the active one, because a shown password goes then too. It asks at once, after a tenth of a second and after another second, for a frame that GPUI put off. A window that can be seen is left alone, and an unlock asks for nothing: a vault is not drawn on a window nobody can see.

A capture of such a window shows the lock screen now. The Dock does not follow: it keeps the small picture the window went there with, whatever is drawn later. So a lock gives every window in the Dock another one, see [closing-and-copies.md](closing-and-copies.md).

### A save that fails after the lock

With a main window nothing has changed: its screen says that the vault is locked and the save failed, and offers to try again or to give the changes up. Without a window nobody would see that. The service then leaves a notice, which the next window shows once: "The last changes to Work.kdbx are not in its file yet. FerrisPass still has them, so don't quit it yet." If a later save works or the changes are given up first, the notice goes. FerrisPass tries such a save again by itself; see [safe-saves.md](safe-saves.md).

## The main window's view

The app holds the view weakly now. It goes with its window, and with it whatever was typed into its fields. The menu bar's check for an overdue lock and "Lock everything" work without it.

The view hears `Locked` and clears the password and key file fields, the editor, the search, a revealed password, a wait for the next one-time code and the confirmations that were armed. It no longer touches the clipboard or the launch files. Then it shows the lock screen of the vault that was on the screen, and after a click on the lock button Ferris falls asleep there; see [p2-07c-ferris-moments.md](p2-07c-ferris-moments.md).

## Tests

| Test | What it holds |
|---|---|
| `idle_time_locks_without_a_window`, `a_session_lock_locks_without_a_window`, `lock_everything_locks_without_a_window` | a copy, a launch file, secure input and the vaults go with the window gone, and again with the window closing in the same update, checked before any observer ran |
| `the_tasks_run_once_and_only_while_there_is_something_to_lock` | one idle check and one watch, none after a lock, both again with the next vault |
| `the_idle_check_follows_the_settings_while_a_vault_is_open` | off and on again in the settings, with the new time |
| `a_session_lock_ends_an_unlock_under_way`, `a_session_lock_clears_a_password_nobody_sent` | nothing opens behind the Mac's lock screen, and no password waits there |
| `the_watch_starts_with_an_app_that_waits_for_a_password`, `a_session_lock_ends_a_download_without_a_vault`, `a_lock_ends_a_sign_in_that_is_under_way`, `a_pending_sync_is_something_to_lock` | the watch is there from the start of the app and over a sign-in to SharePoint |
| `a_wake_up_locks_unless_the_user_is_already_back`, `a_late_wake_up_leaves_the_locked_panel_open` | a late report from macOS does not close a vault unlocked in the last 5 seconds, nor the locked panel, but does lock a vault that is open behind it, or that was being opened already when the Mac went to sleep |
| `a_wake_up_takes_nothing_from_a_user_who_is_back` | a sign-in to SharePoint, a password somebody is typing, however long that takes, and an unlock that has just begun outlast a late report, also with an older password in the other window; a password and an unlock from before do not |
| `a_password_nobody_sends_does_not_stay`, `an_unlock_under_way_does_not_end_with_the_time` | the idle time wipes a password on the lock screen with no vault open, and neither Touch ID nor a dialog comes up by that; a password that was sent opens its vault |
| `a_wake_up_locks_what_was_unlocked_before_the_sleep` | the 5 seconds count from the start of the unlock, sleep included, and a new vault does not cover an older one behind it |
| `a_wake_up_ends_a_touch_id_unlock_from_before_the_sleep` | the same for Touch ID, while the key is derived behind the open panel |
| `a_wake_up_wipes_text_from_before_a_long_sleep` | text typed into the panel is gone with the report once its 30 seconds are over, and stays before that; the panel stays open |
| `a_session_lock_takes_what_was_typed_after_an_earlier_lock` | a panel opened with everything locked brings the watch back, once; a lock takes the text, secure input and the panel |
| `a_wake_up_tries_a_failed_save_again` | the save behind a lock, and that an open panel comes first |
| `the_vault_on_the_screen_is_noted_before_the_lock` | the lock screen is about the vault that was in front when the lock came, whoever locked |
| `a_quit_that_asked_nobody_wipes_too` | the copy and the launch files go when the app quits without the Quit command |
| `whoever_leaves_is_asked_and_gets_there` | Command-L and the lock button ask about an entry that is not saved, and lock after the answer |
| `menu_quits_after_an_overdue_lock_took_the_draft`, `menu_opens_settings_after_an_overdue_lock_took_the_draft` | an entry the lock threw away holds nothing back |
| `cmd_l_locks_a_vault_behind_another_ones_unlock_screen` | Command-L in the panel, locked over the unlock screen of a second vault |
| `the_menu_of_the_app_works_over_the_panel` | "Lock Everything" in the menu while the panel is in front, open or locked, and gray once nothing is left. Asked the way GPUI asks on a Mac |
| `the_menu_of_the_app_locks_once_over_every_window` | the same over the main window, the settings and "About FerrisPass", which listen for Command-L themselves |
| `a_draft_holds_back_the_lock_from_the_menu` | an entry that is not saved, asked about in the main window, with the panel in front and with the main window itself |
| `the_menu_of_the_app_also_observes_an_overdue_lock` | the same entry does not hold back a lock that is overdue, and nothing is locked twice |
| `a_change_of_the_open_vault_wipes_without_a_window` | another vault in front, or a lock that did not come through `lock_all` |
| `a_launch_file_is_kept_for_the_time_the_settings_give` | the user's cleanup time, for each file its own |
| `only_finished_launch_tasks_leave_the_list` | the list does not grow with every sign-in, and no file goes early |
| `the_password_is_gone_before_the_key_derivation`, `a_lock_drops_the_password_kept_for_touch_id`, `a_merge_copies_the_open_vault_after_the_decrypt` | what a lock during a key derivation leaves in memory |
| `lock_everything_adds_nothing_to_an_overdue_lock` | one lock with one reason, and the main window for a save that still waits |
| `each_lock_says_why_once_everything_is_gone` | the reason, and that nothing is left when a view hears it |
| `a_lock_by_itself_does_not_ask` | a lock by the clock takes what was typed, and says so afterwards, also for another folder alone |
| `a_save_that_fails_after_the_lock_waits_for_the_next_window` | the notice, once, and only when there was no window |
| `menu_locks_an_overdue_vault_without_a_main_window` | the vault locks and the locked panel opens |
| `a_queued_change_and_the_windows_place_are_both_kept`, `a_write_that_had_to_wait_writes_the_newest_settings`, `a_change_that_was_not_written_goes_with_the_next_one` | no change to the settings is lost |
| `a_change_made_right_before_quitting_is_on_disk`, `a_change_made_right_before_a_restart_is_on_disk`, `quitting_tries_a_failed_write_once_more`, `a_write_with_nothing_left_waits_for_the_one_under_way` | nor at the end of the app |
| `a_file_that_cannot_be_read_is_not_replaced`, `a_file_that_can_be_read_again_keeps_the_users_settings`, `quitting_leaves_a_settings_file_nobody_could_read` | the defaults never replace a file nobody could read |
| `the_panel_goes_by_the_settings_without_a_main_window` | the panel's clear time and the Mac password choice |
| `a_window_out_of_sight_gets_a_new_picture`, `a_window_out_of_sight_keeps_no_picture_of_what_went`, `a_password_that_went_with_another_app_leaves_no_picture`, `a_secret_that_had_its_time_leaves_no_picture` | a window nobody can see is asked for a new picture, by every lock, by an open vault that leaves the screen, and by the end of a shown password in the main window and in its editor, and one that can be seen is not. An unlock asks none |
| `a_lock_and_its_wipe_have_one_place` in `tests/architecture.rs` | every call that locks, closes the vaults, clears the clipboard or deletes the launch files is on a list, and every line on it has its call |

Each was seen to fail with the rule it names taken out.

`menu_locks_an_overdue_vault_without_a_main_window` was turned around on purpose. Before, the menu refused to open an overdue vault without a main window and left it open.

## Limits

- Without the main window's view nobody notes which vault was on the screen, so the next window opens on the list of vaults.
- The test platform cannot hide the app, so no test closes the window all the way, and the reason `WindowClosed` is not in the test over the reasons. That closing locks is held by the list in `tests/architecture.rs` alone.
- Quit in the Dock, logging out and shutting down ask nobody; only the Quit command and closing the window do. An entry that was not saved is lost then. A save that is still running may be cut off. FerrisPass writes the new vault to a file of its own next to the old one and puts it in the old one's place once it is complete, so the vault file is never half written: it is either the new one or still the old one, without the last changes. In the second case an encrypted, possibly incomplete file named like the vault with `.tmp` at the end can stay next to it. Nothing deletes that file. This is older than this step.
- An unlock or a merge that is deriving a key when the lock comes runs to its end. Until then the key made from the password and the key file stays in memory, and so does the encrypted file. At the end there is a decrypted vault for a moment, for a merge the decrypted remote file, which is thrown away without being opened or shown. That usually takes under a second, a minute or more for a vault whose cost the user allowed, and longer if another derivation is ahead of it, since they run one after the other.
- If the app missed a lock and the panel is open with no vault unlocked, the report after the sleep also leaves alone what waits in the main window: a master password typed there and not sent, and a sign-in to SharePoint. The next real lock takes both.
- If writing the settings fails at the end of the app, nobody is told, and that change is lost. A disk that does not answer holds up the end of the app. The note that the menu bar reminder was shown is written on its own and can be lost at a quit; the reminder then comes once more.
- After a crash or a forced quit the files for SAP GUI stay until the next start, whose sweep deletes those older than 60 seconds.
- In a test GPUI draws every window by itself. The tests over windows nobody can see hold that a window is asked for a new picture, and only a Mac shows that macOS takes it.
- The notifications from macOS are replaced by a stand-in here. The real ones are covered in `src/session_lock.rs`.
- An idle lock with a draft open and the window gone says nothing about the draft: the draft went with the window.

## Check by hand

1. Set the auto-lock to one minute and the clear time to Never. Unlock, copy a password, hide FerrisPass with Command-H and work in another app. After a minute the shell in the menu bar lies flat, and pasting gives nothing.
2. The same with the screen locked instead of the wait. Unlock the Mac: FerrisPass is locked.
3. Start an unlock with the master password and lock the screen at once. Unlock the Mac: FerrisPass is locked.
4. Sign in to SAP GUI and quit FerrisPass at once from the Dock. The folder `ferrispass-launch-` with your user id in `$TMPDIR` is gone.
5. Change two settings one right after the other, press Command-Q at once and start again. Both are there, and the window is where it was. The same with Quit in the Dock: both settings are there.
6. Open the quick access panel over a locked vault, type a few letters and put the Mac to sleep. Wake it up: the panel is gone or its field is empty.
7. Set the auto-lock to one minute, unlock, and put the window in the Dock with the yellow button. After a minute its picture in the Dock is a closed chest, and the window as it comes back shows the lock screen. The same with the window covered by another one and a look at Mission Control.
