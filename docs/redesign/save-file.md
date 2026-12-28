# Saving a file of an entry

A file in an entry could be seen and not used: there was no way out of the vault. "Save As…" is that way, and the only one. FerrisPass opens no file and lets none be dragged out, because either would put a copy somewhere nobody chose.

The encrypted copy of a vault that cannot be saved goes the same way, with the differences [below](#a-copy-of-a-vault).

The code is in `src/app/services/save_file.rs`, the panel in `src/platform/save_panel.rs`, and the rows on the page in `src/ui/windows/main/files.rs`.

## On the page

Every file of an entry has a quiet row below the fields, with "Save As…" at its end. So has every file of an earlier version. The first five stand there, and "7 more files" shows the rest. An entry can have a thousand, and the page draws each row in every frame, so one press shows 100 at most: that takes 14 ms, and a thousand rows took 115. From about 500 rows on every frame takes longer than it should. If somebody ever has an entry like that, the page can draw only the rows that are on the screen. A file with nothing in it says "empty".

- **A press means the file that was drawn.** The row keeps the place of the file and its name, and a version also what the page had seen of its entry. If a sync has put another file there, nothing is saved. The page begins again at its top, says there that the entry has just changed, and shows what is in it now. From a version it is the list of the versions that says so.
- **On the page of the entry the name decides.** If a newer file has the same name by the time of the press, that one is saved. The page shows the entry as it is now, and the newer file is what somebody means there. For the same reason "Saving…" stays on the row of that name while the older one is still being written.
- While the panel asks, the verb is gray and takes no second press, and a press on another row does nothing. While the file is written, the verb says "Saving…".
- If macOS does not open the panel, the row says so. That happens when another app has come to the front in that moment, or when the window has a sheet already.
- "Saved" stands before the verb until somebody goes to another page or the entry changes. A file with the same name that came later was not saved.
- The reason for a refusal stands under the row until the next press. If another entry or the form is there by then, the head of the list says it, with the name of the file. The page about a version closes for that. There a long name is cut to 36 characters, so that the reason is what one reads. VoiceOver reads out all of it.
- A lock forgets all of it.
- A file is always one row. A long name is cut in the middle, and all of it is in a tooltip. In a narrow entry the German verb is shorter, and a check stands for "Saved".
- Of a very long name the page looks at the first 10,000 bytes. If nobody can read anything there, the row says "Untitled file". The panel still gets the whole name.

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

## A copy of a vault

The sheet about a failed save has "Save an encrypted copy…" ([closing-and-copies.md](closing-and-copies.md)). `save_a_copy` uses the same panel, the same part on the disk and the same stop. What is different:

- The panel suggests the name of the vault and the day, and says that the copy is encrypted and what opens it.
- FerrisPass has made this file, so it gets no mark of a download.
- It is encrypted in the background, and opened once with the vault's key, before its first byte is written. A stop between the two ends it there.
- The place of the vault's own file is refused, under any name that leads there, and also if nothing is there at the moment. Large and small letters count as the same then, and so do the two ways to write an umlaut.
- Whoever asked for it hears what the file looks like right after the write, to find out later whether it is still there.
- After the move FerrisPass also has macOS write the folder to the disk, because the changes may be nowhere else.

## When it ends early

`stop_all` belongs to the wipe of the lock service, so it runs at a lock, at quitting and when another vault comes on the screen. It lets go of the file in memory, closes the panel, and stops the writing. What was begun on the disk is deleted in the background, so that a disk that hangs does not hold up a lock. Quitting waits a moment for it.

A lock that asks about an unsaved entry first closes the panel, because the question is behind it. What is being written goes on until the lock is there.

Some disks delete no file that is open. Then the part goes as soon as FerrisPass has closed it.

A write that fails and is stopped before anybody has heard of it counts as stopped. After a lock nobody needs the reason.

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
6. Go to "Save As…" with Tab, press Return, and cancel the panel with Escape: the keyboard is back on the verb.
7. Save a file called "report.sql": it has exactly that name, and not "report.sql.s".
8. Save a `.command` file or an app in a zip file and open it in Finder: macOS asks first. A PDF opens as always, and a key file still opens its vault.
9. With VoiceOver on: the row says the name, the verb says "Save “name” as…", and "“name” is saved" is read out once.
