# The menu bar item

FerrisPass shows a small shell in the Mac menu bar. A raised shell means at least one vault is unlocked. It stays raised when you switch to another vault's password prompt and can still get back to the first vault without a password. Lock everything remains available there. Once all vaults are locked the shell lies flat.

While a copy FerrisPass made is on the clipboard, the raised shell also shows how long it stays, and the menu starts with lines that say how things are. Both, and the commands for them, are described in [p1a-25a-menu-bar-status.md](p1a-25a-menu-bar-status.md).

Click the shell to open Quick Access over the app you are using. Click again to close it. Right-click or Control-click for the commands below.

| Command | What it does |
|---|---|
| Quick Access | Opens Quick Access. If the panel still has focus, it stays open. Losing focus closes the panel and wipes any masked input. |
| Open FerrisPass | Brings the main window forward. |
| Sync now | Syncs the unlocked vaults that sync. Only there where one does. |
| Clear clipboard now | Clears the copy FerrisPass made. Only there while it is on the clipboard. |
| Lock everything | Locks every vault, with or without a main window. This row disappears when everything is locked. |
| Settings | Opens settings in the main window. |
| Quit | Takes the same path as Command-Q, including the prompt for an unsaved draft. |

Settings reaches the main window even when no field has focus. Lock everything needs no window, as described in [p1a-13-lock-without-a-window.md](p1a-13-lock-without-a-window.md). A successful lock stays in the background. If an unsaved draft blocks Lock everything or Quit, FerrisPass brings the editor and its warning forward. The draft stays open and the vault remains unlocked.

## How it works

The desktop app installs the item once. Its button and menu rows share one click target on the main thread. The item and target are held until process exit so that thread-local cleanup cannot release the target first. The target sends events through a channel. AppKit opens the menu in the button callback. Its texts are made at that moment, from what the app last left for it. While the menu is open, the target ignores nested button clicks but accepts a row selection. The app can replace the rows for the next menu while this one is open. Each visible row carries a stable command ID. If the vault locks, choosing Settings still opens settings even though Quit has moved into that position in the next menu.

The button requests both left and right clicks on press and timestamps each click before opening a menu or sending it to the app. A delayed click cannot restart the idle interval at delivery or replace newer input. Choosing a row adds no second tick. Installing the item and refreshing it leave the idle clock alone. The lock service separately sets the clock when it starts the idle check on unlock.

The menu opens on press and takes the release of the mouse button with it, while the button in the menu bar still waits for that release. Until the next click AppKit then handled no activation and no unhide: after Settings over a hidden app the main window showed, but macOS went on listing FerrisPass as hidden. So the click target queues the release again once the menu has closed, in FerrisPass's own event queue only. On macOS 27.2, with a press sent to the real button over a hidden app, the app came back shown and active six times out of six with it and never in three without.

The image combines a base, a flat or tilted shell and a keyhole that turns with the shell, or the level of a copy in its place. FerrisPass draws each at 18 and 36 pixels the first time and keeps it. AppKit colors the 18-point template. The image description gives the app name and the state. The command registry supplies the words of the commands. Neither the menu bar service nor the native item logs any text.

## Touch ID and focus

Opening Quick Access or using the menu bar while the vault is waiting for a password makes Touch ID wait for confirmation on this visit. This also applies when Quick Access puts the most recent vault on the unlock screen. Closing the panel or dismissing Settings can give the main window focus again. Neither action asks for a fingerprint.

The main window checks eligibility both when it schedules an automatic prompt and when the deferred action runs. A request already with macOS can still finish. Return and the unlock button in the panel still work, as does the main window's Touch ID button. A fresh request from the main window or a normal launch can use automatic Touch ID again.

While the system request is pending, the main window pauses manual entry. After an approved request fails to open the vault, returning to the main window still requires a deliberate retry. The test starts from a click on the menu bar item, supplies an incorrect password through the test store and returns focus to the main window. The store sees a second request only after the explicit unlock action.

## The notch

A full menu bar can hide the FerrisPass icon. On a MacBook, AppKit reported the same button position with the icon visible and hidden. FerrisPass therefore checks only whether the display that holds the button has a camera cutout. The tip can appear even when the icon is visible.

Open Quick Access with Control-Option-Command-P on that display. A short reminder appears above the search field, even when the vault is locked. The first time the line is painted, FerrisPass records that it has been shown. It stays for that opening and goes away when you close the panel. If the setting cannot be saved, the reminder stays dismissed until you quit and may return on the next launch. The reminder updates only its own field in the settings file. A failed reminder write stays quiet. A failed change you make in Settings still reports an error.

The line uses the registered shortcut's key names. It has no button or live region. Tests check its exact text against a vault with distinctive names, then check secure input, masked typing and the first request to the biometric store separately.

## What the tests cover

The image tests compare both shapes at both scales, inspect the pixels and clear margin, and decode the PNGs. A stand-in for AppKit delivers events through the same channel as the native item. The tests drive the panel, exercise each command and watch the lock state, the idle clock and the list of visible windows. They collect the image descriptions and menu titles through a lock cycle with distinctive test data. A fake biometric store records no retrieval on opening the locked panel, waiting or using the menu. Return in the panel then causes one retrieval. Tests explicitly activate the main window after Open FerrisPass, after closing Settings and after dismissing Quick Access. A separate test inserts a confirmation requirement after scheduling and before the deferred call.

## Deviations

The menu has seven commands instead of nine. The icon has ten states instead of 38. There is no eye, dot or preference to turn the item off. The reminder is a line in Quick Access. There is no practice button.

## Limits

Only opening the panel with the enabled, registered shortcut checks the display, and only until the reminder has been shown. A missing item, window or display leaves the reminder pending. FerrisPass does not watch for the menu bar filling up later. If the shortcut is off or you only use the Dock or the menu bar, you will not see the reminder.

The left button acts on press. When the panel loses focus, it may close before the click arrives. For 300 ms after the panel closes itself, the item ignores a click that would reopen it. This can also swallow a deliberate click just after Escape. The keyboard shortcut still works. Each new panel starts with a clear timer. In the test, the panel ignores a click 50 ms after focus loss and reopens on a second click 450 ms later. A separate source check looks for LeftMouseDown. Only a Mac run can confirm what happens during a long press.

The tests request the main window itself and check which window becomes active. They also deliver a choice after a simulated panel focus loss. When the panel closes under an open menu, dismissing the menu shows nothing, and Quick Access opens the panel again. Menu behavior and restoring a minimized window from the Dock still need a Mac check.

Source tests inspect the native calls, main-thread guards, target ownership and selectors. They cannot establish what macOS draws, which events it delivers, or where the menu appears. The render text scan covers the window and design system code. A separate test compares the service's rows with the registry. The tests do not exercise a real keychain or establish how VoiceOver announces the image.

A test delivers a click 65 seconds late with a 60-second app idle limit. The regular auto-lock task locks the test vault while the simulated menu is still open. The test executor continues to run. Separate tests delay the timer. At selection or dismissal, the app checks the same deadline before acting. A lock clears the previous search and results before Quick Access can reopen. The check needs no main window. Check the same timeout with a native menu on a Mac to see whether the lock task can run during menu tracking.

## Mutation probes

The following changes were tried in disposable copies. Each caused the indicated test to fail.

| Deliberate change | What caught it |
|---|---|
| Use one shell twice or give a part color | Shape comparison and pixel tests |
| Drop the template flag, add an unsafe site or remove a main-thread guard | Native calls, unsafe site count and guard tests |
| Keep the click target only locally, take the stored value out or misspell a selector | Ownership and selector tests |
| Show the menu from the service or read settings in the click target | Callback and call site tests |
| Ignore either click or count a vault update as activity | Idle clock tests |
| Dispatch to the current focus when nothing has focus | Lock everything and Settings failed to reach the main window |
| Leave the editor hidden on a refused lock or quit | The tests saw no request to show the warning |
| Keep the previous panel's dismissal time | The next click failed to open Quick Access |
| Omit the guard against nested button clicks | The native source check failed |
| Always toggle after focus loss | Click after the panel closes itself |
| Skip the new menu on unlock or redraw on every notification | Menu and image histories |
| Put a vault name in the description or hard-code a row | Test vault markers and registry comparison |
| Run the panel's primary action as part of opening it | Biometric retrieval count |
| Add logging in either module | Source scan for output calls |
| Resolve a choice by its current position or send an index in place of a command ID | Settings across a lock and the visible row's ID |
| Look only at the active vault or replace the lock action with opening the window | Locking a parked vault and the command tests |
| Never save the flag, save it when deciding to show the hint or save it during opening | Reopening and checking the flag before and at first paint |
| Write an older copy of all settings with the reminder | The test found its newer auto-lock timeout replaced |
| Send the reminder through the regular settings save path | Unexpected main window notification on a failed write |
| Request the hint on a click or read the display on every paint | Click and display read counts |
| Ignore the cutout or query the main screen instead of the button's screen | Display cases and native source check |
| Give the line an alert role or append the test vault name | Accessibility node and exact painted text |
| Require the new settings field | Reading an older settings file |
| Mark the hint while disabled or ignore a refused registration | Disabled and unavailable shortcut cases |
| Skip secure input with the hint present | Secure input transitions on focus and close |
| Clear the buffer on render or append typed characters to the reminder | Masked length and exact painted text after typing |
| Trigger the Return action while drawing the hint | Biometric retrieval before confirmation |
| Omit confirmation on menu events | Main window activation after Open FerrisPass and after dismissing Settings |
| Omit confirmation for a recent vault or an already pending vault | Opening after a lock or returning from the shortcut |
| Skip the check in the deferred prompt | A request queued before Quick Access still reached the biometric store |
| Keep requiring confirmation on a fresh main-window visit | The normal automatic prompt never started |
| Leave out the release after the menu | `the_menu_is_shown_only_from_the_click_target` |

## How to check this on a Mac

Use a test vault set up for Touch ID and an empty TextEdit document.

1. With the cursor in TextEdit, click the item. Quick Access should appear with TextEdit still active. Press the shell again and hold for half a second. The panel should close on press and stay closed on release. Reopen it, type `nhq`, then press Escape twice. The cursor should return to TextEdit.
2. Right-click the item and compare the commands under it with the table above. Look for any vault or entry text. Dismiss with Escape. Try Control-click and choose Quick Access, Open FerrisPass and Settings in turn.
3. Choose Lock everything. Look for the flat shell and the shorter menu. Click the shell and wait. The panel should offer Touch ID without a system prompt. Press Return and use Touch ID. Look for the raised shell.
4. Compare both shapes against a light and a dark menu bar. The item should pick up the system color and highlight when pressed. It should have no text beside it.
5. With a test vault open, choose Hide from the FerrisPass Dock menu. Check that the main window disappears. In TextEdit, click the shell, type `nhq` and press Escape twice. Open the panel again with Control-Option-Command-P and dismiss it. The item should stay visible throughout, the main window should stay out of sight and FerrisPass should be hidden again after each dismissal.
6. Start with fresh test settings and the menu bar on a display without a notch. Open and close Quick Access with the shortcut. Expect no reminder. Move the menu bar to the MacBook display, click the icon and close the panel. Expect no reminder yet. Fill the menu bar, lock the test vault and use the shortcut. Check the reminder above the field and the absence of a Touch ID prompt. Type `nhq` and check for three dots. Press Return, unlock and check the search. Close and reopen with the shortcut, then quit, relaunch and try again. The reminder should be gone both times.
7. With the main window in front, lock the test vault again. Click the shell and dismiss the panel. Choose Open FerrisPass, then Settings. Close Settings. Switch to TextEdit and back. Check for no automatic prompt throughout. Open Quick Access with the shortcut and dismiss it. Return to the main window and use its Touch ID button. Expect one prompt. On a fresh launch with the same enrolled vault, check that automatic Touch ID can still start.
8. Edit a disposable entry without saving. Hide FerrisPass, open Quick Access and choose Lock everything from the menu. Check that the editor appears with the draft and warning intact and the shell stays raised. Save the draft. Start a fresh edit and repeat with Quit once. Check that FerrisPass stays open and the draft is intact. **Do not choose Quit again.** A second request would discard the draft and quit. Save the draft, switch to TextEdit and choose Lock everything again. Expect a flat shell with TextEdit still in front.
9. Set the test profile to lock after one minute of app inactivity. Turn off the separate Mac idle setting. Unlock and right-click the shell. Leave the menu open without input for 75 seconds. Record when the shell goes flat. Dismiss with Escape and check that the vault is locked. Record separately if it locks only after dismissal. Repeat with a search open in Quick Access. After the same wait, choose Quick Access from the menu. Expect the locked panel with no previous search, results or automatic Touch ID prompt. Restore both settings.
10. Hide the app, open Quick Access and use Control-click on the shell. Try Settings. Repeat with a right-click held for half a second. Check that the menu appears on press and the main window stays hidden until you choose Settings. Repeat and dismiss with Escape. The main window should stay hidden. With VoiceOver enabled, check that activating the button opens Quick Access. After Settings, open the Dock menu without clicking anywhere first. It should offer Hide.
11. Minimize the main window with Command-M before each attempt. Try Open FerrisPass, Settings and one lock attempt with an unsaved test draft. Check that the window returns from the Dock each time. If the warning is hidden, restore the window from the Dock and save the draft before trying again.

Initial implementation and local testing took about two hours of active work before review.
