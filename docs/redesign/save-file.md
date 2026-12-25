# Saving a file of an entry

A file in an entry could be seen and not used: there was no way out of the vault. "Save As…" is that way, and the only one. FerrisPass opens no file and lets none be dragged out, because either would put a copy somewhere nobody chose.

The code is in `src/app/services/save_file.rs`, the panel in `src/platform/save_panel.rs`. So far nothing in a window calls it.

## The panel

It is the save panel of macOS, as a sheet on the window. It says "The vault does not protect the saved file any more", and has the name of the file in its field.

- The name comes out of the vault, and in a shared one others write it. `name.rs` makes a name for one file of it: "/" and ":" become "-", signs nobody can see and signs that turn the direction of the text go, a row of spaces becomes one, a dot in front goes, and of a long name the end stays, because it says what kind of file it is. Where nothing is left it is "File". The field shows the result, and whoever saves can change it.
- The panel is our own and not the one of GPUI. That one cannot be closed by the app, which a lock has to do. It also shortens some names after macOS has asked whether to replace a file, "report.sql.s" to "report.sql", because macOS sometimes adds such an ending by itself. The answer can then be about another file than the one that is replaced. Ours takes the place as macOS gives it.
- It comes up a moment after the press, and only if the window is still in front and no lock came. There is one in the whole app: while it asks, a second press does nothing.

## Writing

`write.rs` writes a new file beside the place, for this user alone (mode 600), and moves it there once all of it is on the disk.

- Where nothing was when the place was chosen, the move fails if something is there by now. macOS does both in one step. Some disks, such as a USB stick or a server, can't do that. There FerrisPass looks first and moves then, and a file that another program puts there in that very moment is lost.
- What macOS has asked about is replaced only while it is still the same file, with the same size and the same time of the last change. Between that look and the move is such a moment too, on every disk.
- A vault is never replaced, whatever its name. It is known by how the file begins. The question of macOS is about a name, and a wrong click there would cost all passwords. A file nobody can look into is not replaced either: it can be a vault that is only in iCloud at the moment.
- After an error the part beside the place is deleted, and the place is as it was.

Every saved file gets the mark macOS puts on downloads (`com.apple.quarantine`), before its first byte is written. Others can have put a program into a shared vault, and nobody can say later where a file came from. macOS then asks before it opens a program or a script with the mark. It says that FerrisPass saved the file, and when. It names no vault, no entry and no address. FerrisPass writes it itself and not through macOS, which would also enter it in a list of all downloads.

## When it ends early

`stop_all` belongs to the wipe of the lock service, so it runs at a lock, at quitting and when another vault comes on the screen. It lets go of the file in memory, closes the panel, and stops the writing. What was begun on the disk is deleted in the background, so that a disk that hangs does not hold up a lock. Quitting waits a moment for it.

A lock that asks about an unsaved entry first closes the panel, because the question is behind it. What is being written goes on until the lock is there.

Some disks delete no file that is open. Then the part goes as soon as FerrisPass has closed it.

Whoever stops and whoever writes share one mutex for the part on the disk: after a stop no part is made, and none is moved. A random test goes through the orders in which that can happen.

A file that is at its place already stays there. It was saved.

## What it does not do

- The file is an ordinary one from then on. It stays after a lock and in backups, and FerrisPass does not know where it is.
- A folder can give its files more readers than the mode says, with an access list that they inherit.
- If FerrisPass or the Mac crashes while it writes, the part stays, as `.ferrispass-….part` in the folder that was chosen.
- Some disks keep no marks. The file is saved there without one, and FerrisPass does not say so. The mark also does not stop somebody who runs the file in Terminal.

## To check on a Mac

1. Save a file. The panel hangs on the window, has the name in its field with its ending, and the sentence above it. The file opens, and Finder shows that only you can read it.
2. Save it again under the same name: macOS asks, and after "Replace" the new one is there.
3. Choose a vault as the place, answer "Replace": it is still there and opens, and the page says why nothing was saved.
4. Lock with the menu bar item while the panel is open: it closes, no file is there, and the lock screen takes the keys. With an entry that is not saved, the panel closes and the question can be answered.
5. Let the Mac lock itself while it is open: the same.
6. Cancel with Escape: the keyboard is back where it was.
7. Save a file called "report.sql": it has exactly that name, and not "report.sql.s".
8. Save a `.command` file or an app in a zip file and open it in Finder: macOS asks first. A PDF opens as always, and a key file still opens its vault.
