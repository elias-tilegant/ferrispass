# Closing the window, and a copy when a save cannot work

Three things around the end of a vault on the screen: what the Dock shows after a lock, what closing the main window does, and how nobody has to write anything down when the vault's file cannot be saved.

## The picture in the Dock

macOS takes a small picture of a window as it goes to the Dock, and shows it there until the window is back. Drawing the window again changes nothing about it. A vault that locked by itself afterwards was still in the Dock, small but there.

So a lock gives every window of FerrisPass that is in the Dock a tile of its own (`src/platform/dock_picture.rs`): the lock screen as a small window, with Ferris asleep on the chest, "FerrisPass is locked" in the language of the app, the field with its button, and the icon of FerrisPass over the corner. It is light or dark as FerrisPass is at the lock, also where that was chosen in the settings and macOS looks different.

- **It looks like a window because it is a view.** macOS stretches the picture an app gives a window for the Dock (`miniwindowImage`) over the whole square, and leaves out the icon it puts on the windows of other apps. A view in the tile keeps its shape. The icon is missing there too, so FerrisPass draws it: the one of the running app, in the place where macOS has it.
- **It says nothing about a vault.** Not which one it was, and not how many. All that reaches it is light or dark and the title from the catalogue.
- **It is there before the lock is over,** or, for a window that is still on its way to the Dock, once that has arrived, up to about a second later. A Mac that locks can be asleep right after that. So what takes time, the drawing, the icon and the font, is made ready two seconds after an unlock, and a lock only puts it together.
- **Ferris is the one of the lock screen.** He is drawn from the same parts in the same pose (`Ferris::asleep_as_svg`), so a change there is one here.
- **A window that is on its way is caught.** Until it has arrived there may be nothing to draw on. The lock looks again for as long as the way can take, and once more when a window goes out of sight while nothing is open. That can be long after the lock, if the Mac went to sleep on the way. Each look draws a tile that has the view again: as long as the Dock has no tile for the window macOS draws nothing, and does not say so.
- **It goes once the window is back on the screen, and not with the next unlock.** Quick Access can open a vault while the window is still in the Dock, and what the Dock would show then is the old picture. Every look takes it from whatever is on the screen, also the one at an unlock.
- **A window that goes there with an open vault goes as it is.** Passwords that show are covered first, also in the form of an entry.

## Closing the main window

Closing locks, as it always did. "Lock when the main window closes" in the settings, under "Locking and copying", switches that off. Then the window goes and nothing else happens: the vaults stay open for Quick Access and the menu bar, and the other locks go on as before.

- **Nothing is asked, since nothing goes.** An entry that is not saved, a dialog and a question are there when the window is back. If FerrisPass locks before that, the entry waits [behind the lock](entry-behind-a-lock.md) and is there again once somebody has unlocked and is in the window. A save that runs goes on, and one that failed is tried again.
- **Nothing secret waits behind it.** What was shown is covered, and a master password that was typed and not sent goes.
- **The Dock always brings it back,** also with the icon in the menu bar switched off.
- The window of the first start goes on locking, because a new master password is typed there.
- A settings file from before reads it as on. An older FerrisPass does not know the setting and locks.

## An encrypted copy

Two failures no save can get over: another file has the name of the vault, or the vault's file has another password by now. FerrisPass overwrites neither. The way out was to note down what had been changed, lock, discard and type it in again, and what somebody notes down there is a password.

Now the sheet about a failed save has "Save an encrypted copy…". The panel of macOS asks where, with the name of the vault and the day in its field, and the whole vault as it is in memory goes there as a KDBX file with the same master password and key file. The sheet stays open and says where the copy is, what opens it and what comes next: lock, discard, unlock, and carry over from the copy what is missing.

- **Where nothing else helps it is the button for Return.** That is after the two failures above. For the others, where a save may still work or somebody can do something about it, the button stands by itself above the row, and Return is still "Save again".
- **Some failures have no copy.** Of a vault that is larger than FerrisPass opens there would be one that nobody gets into again, and in the old format FerrisPass writes none. With two versions of the same thing somebody only has to choose. A save that is only not confirmed has everything in the file.
- **A copy is no save.** The vault counts as not saved, FerrisPass goes on trying where that can help, and a lock still waits. `AppState` remembers where the last copy of each vault went and what was in the vault then (`src/app/state/copies.rs`). After the next change the sheet says that the copy does not have it, and after a save that works nobody hears of the copy again.
- **The question before changes are discarded names the copy**, but only if every vault that waits has one with all of its changes. Otherwise it says that they are lost, as before. An entry that was still being edited is named too if it goes with them (`the_question_names_an_entry_that_does_not_come_back`).
- **A copy that is gone is not named.** Somebody can delete it, move it or take its disk away, and would then discard the only changes there are. So FerrisPass looks every two seconds, in the background, whether the file is still at its place with the size and the time it had right after it was written. If not, or if the disk has not answered after a second, every window speaks as if there were no copy. The question does so too until a look of its own has found the copy. The number of the file is not compared, because a disk that was away can give out new ones.
- **What is typed into an entry and not saved there is not in the copy,** and the sheet and the line in the editor say so. That is so for an open entry and for one that still waits for its editor.
- **What opens the copy is what opened the vault.** If the vault's file has another password or key file by now, the panel and the sheet say that the copy opens with the old one, and the lock screen says that the vault needs the new one.
- **With another password or another vault in the file, an entry that is not saved comes first.** What waits [behind the lock](entry-behind-a-lock.md) opens only with the key the vault had, and only for that vault. Whoever discards the changes and unlocks what is there now would lose it. So while an entry has changes that are not saved, the sheet, the line in the editor and the lock screen do not lead to "Discard changes". They say to save the entry and then another copy, on the lock screen after an unlock with the password from before. With several vaults behind the lock it speaks of "one of these vaults", because the entry need not be in the one it names. That unlock works, saving puts the entry into the vault in memory, the file stays as it is, and the new copy has the entry (`an_entry_leaves_a_vault_with_another_key_in_a_copy`). Before there is a copy, the lock screen says that discarding also loses the entry. If it is the same vault with the same password, nobody hears of this: the entry comes back after the discard, whatever kept the save from its file.
- **It is written like a file of an entry** (`src/app/services/save_file.rs`, [save-file.md](save-file.md)): beside its place, for this user alone, and moved there once it is whole. Before that FerrisPass opens what it has written with the vault's key. It never replaces a vault, and it never goes to the place of the vault's own file, also if nothing is there at the moment.
- A lock closes the panel and stops the writing. Encrypting takes as long as the vault takes to unlock and cannot be stopped in the middle. If the lock comes then, the result is thrown away without being opened, and nothing gets on the disk.

In the editor of an entry the button of the bar is "What to do" after these two failures and opens the sheet. It used to have none. It is the same where the file is gone while its folder is there, because "Create it again" is in the sheet: another save alone never makes the file. What was typed since the save goes into the vault first, with "Save".

## The lock screen

**The reason stands above the buttons.** On the screen behind which a failed save waits it stood below, so that a longer reason moved no button. But whoever reads from the top came to the buttons first and learned afterwards what they are about. What is lost with "Discard changes" stands above its button as well. While FerrisPass tries again nothing moves. The screen of a vault that nothing opens, because its file is gone or damaged, has its sentence above the button too.

**A file that is missing can be looked for again.** FerrisPass looks when the lock screen comes up and each time its window comes to the front. Somebody who connects a disk with the window in front of them had to go to another app and back. Now "Look again" stands below "Choose another vault…", which is still the main button. If the file is there, the field for the password comes. If not, a sentence below the buttons says so.

## Check by hand

1. Unlock, put the window in the Dock with the yellow button, and lock with the menu bar item. The Dock shows a small window with Ferris asleep, "FerrisPass is locked" and the icon of FerrisPass at the bottom right. Click it: the window comes up with the lock screen.
2. The same, but lock while the window is still flying to the Dock.
3. Close the lid while the window flies to the Dock with an open vault. Open it, unlock the Mac, and look at the Dock before you click anything: the small locked window.
4. Put the locked window in the Dock, unlock in Quick Access, and look at the Dock: still the locked one. Change the look in the settings and lock again: it has the new one. Unlock, click it, and put the window there again: now it shows the vault.
5. Click the window in the Dock and press the shortcut for the lock at once. Then unlock, and put the window in the Dock: it shows itself.
6. The settings in the Dock beside it get the same picture. With "Dark" chosen in the settings on a light Mac it is dark.
7. Switch off "Lock when the main window closes", change an entry without saving, and press Command-W. Quick Access finds entries at once. Click FerrisPass in the Dock: the entry is there with the change.
8. The same with the red button, and with the icon in the menu bar switched off.
9. Unlock a vault, put another KDBX file in the place of its file in Finder, change an entry and save. "What to do" opens the sheet, and Return opens the panel with "name date.kdbx". Save it, and the sheet says where it is. Open the copy with the same password: the change is in it.
10. Go on from there as the sheet says and lock. Put the copy in the trash in Finder: "Discard changes" says that the changes are lost. Put it back: it names the copy. Discard, and the vault opens as it is in the other file.
11. Change the master password of the vault in another app while it is open here, change an entry, save it and save a copy. Then type into an entry without saving and lock: the lock screen says to unlock with the password from before first, and the question behind "Discard changes" says that the changes to the entry are lost. Do what it says. Once the second copy is there, it leads to "Discard changes", and the second copy has everything.
12. The same as 10 with a copy on a stick, and the stick pulled out before "Discard changes" and put in again.
13. Choose the place of the vault's own file in the panel and answer "Replace": nothing is replaced, and the sheet says why.
14. Lock with the menu bar item while the panel is open: it closes, and no file is there.
15. Lock, move the vault's file to another folder, and click FerrisPass. The screen says that the file is gone. Press "Look again": it is still not there. Move the file back with FerrisPass visible beside Finder, and press it again without clicking the window first: the field for the password is there.
