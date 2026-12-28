# Closing the window, and a copy when a save cannot work

Three things around the end of a vault on the screen: what the Dock shows after a lock, what closing the main window does, and how nobody has to write anything down when the vault's file cannot be saved.

## The picture in the Dock

macOS takes a small picture of a window as it goes to the Dock, and shows it there until the window is back. Drawing the window again changes nothing about it. A vault that locked by itself afterwards was still in the Dock, small but there.

So a lock gives every window of FerrisPass that is in the Dock a picture of its own (`src/platform/dock_picture.rs`): a closed chest on green ground, in the shape of a window. It is one picture for light and dark, drawn from the parts of the chest in `assets/brand/ferris` and the colors of the light theme.

- **It says nothing about a vault.** Not which one it was, and not how many.
- **A window that is on its way is caught.** Until it has arrived macOS does not call it one in the Dock. The lock looks again for as long as the way can take.
- **It goes once the window is back on the screen, and not with the next unlock.** Quick Access can open a vault while the window is still in the Dock, and what the Dock would show then is the old picture.
- **A window that goes there with an open vault goes as it is.** Passwords that show are covered first, also in the form of an entry.

## Closing the main window

Closing locks, as it always did. "Lock when the main window closes" in the settings, under "Locking and copying", switches that off. Then the window goes and nothing else happens: the vaults stay open for Quick Access and the menu bar, and the other locks go on as before.

- **Nothing is asked, since nothing goes.** An entry that is not saved, a dialog and a question are there when the window is back. A save that runs goes on, and one that failed is tried again.
- **Nothing secret waits behind it.** What was shown is covered, and a master password that was typed and not sent goes.
- **The Dock always brings it back,** also with the icon in the menu bar switched off.
- The window of the first start goes on locking, because a new master password is typed there.
- A settings file from before reads it as on. An older FerrisPass does not know the setting and locks.

## Check by hand

1. Unlock, put the window in the Dock with the yellow button, and lock with the menu bar item. The picture in the Dock is a closed chest. Click it: the window comes up with the lock screen.
2. The same, but lock while the window is still flying to the Dock.
3. Put the locked window in the Dock, unlock in Quick Access, and look at the Dock: still the chest. Click it, and put the window there again: now it is the window.
4. The settings and "About FerrisPass" in the Dock beside it get the same picture.
5. Switch off "Lock when the main window closes", change an entry without saving, and press Command-W. Quick Access finds entries at once. Click FerrisPass in the Dock: the entry is there with the change.
6. The same with the red button, and with the icon in the menu bar switched off.
