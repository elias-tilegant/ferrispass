# Earlier versions of an entry

The last line of an entry says when it was changed and how many earlier versions there are. In the new main window that number opens them: a list, and from there each version with the way to bring it back. The old window has no such list.

The core is `src/keepass/document/versions.rs`, the model `src/ui/vm/main/versions.rs`, the pages `src/ui/windows/main/versions.rs` and the rows `version_rows.rs` of the design system.

## The list

The entry as it is stands on top, with the time of its last change. It opens nothing, and with it every line below reads as a state and not as something done at that time.

Below it the versions, newest first: when each was made, and what was different in the version after it. "Password and Website" is what somebody looks for who misses a password, and a date alone would not tell. At most three parts are named, those somebody signs in with first, and the rest is a number.

- A part is different when its value is. What programs write by themselves is not: an access time, the protection of a usual field, a field that is empty in one and missing in the other, tags in another order, marks of FerrisPass.
- The names of own fields are named, values never. `EntryVersions` holds none, and its `Debug` prints no name either.
- A version without a time says "no date" and keeps its place. The order is that of the file, as everywhere ([architecture.md](../architecture.md#order-of-the-earlier-versions)). A time in the future is shown as it is.
- A hundred rows at first, and a hundred more with each press on "Show more". Values are read when somebody opens a version.
- The list is read once for each state of the vault, and of a long name of a field it holds the start. The limits of the [page of an entry](damaged-vaults.md#the-main-window) are those of a version too. Both random tests there read the versions of every vault they open, and bring some back.

## One version

It looks like the page of the entry: its title and icon of then, the same lines on the same axis, secrets covered. It is not the entry, so it does less.

- Only the button of a line copies. A click on the value does nothing, and no key copies, edits, deletes or signs in while a version or the list is open.
- The eye shows a secret for 60 seconds, and a lock, another window in front, another version or the way back cover it.
- A copy goes the way of every copy and is cleared like one. It says so at its line, and in the head of the list once the version is closed ("Password (earlier) copied"). The password of today never says that it was copied. The entry does not count as used.
- Its tags and the names of its files stand below, as on the page of the entry. Otherwise "Changes: Files" would not say which.
- A one-time code is not shown from an old key, because nobody could tell it from the one of today. The page says that there is one.

## Beside the editor

While an entry is edited the form stands in the place of its page, and the number that leads here is not there. No key leads here either. A new entry can begin over the list or over a version, with "+" or Command-N. Whoever gives it up is back where they were, and after a save the new entry shows.

An edit can still wait for its file when a version comes back. Without the edit the entry then holds what the version holds, and that is what is left when the edit is given up. If only a try to save has made that version, no file has it: it is still the edit. Its picture comes back without the edit as well, and that is no mistake: no editor changes a picture, so it is no part of the edit. The random test of the editor's core brings versions back at any time (`src/keepass/document/editing/random.rs`).

## Bringing it back

`VaultDocument::bring_back` writes what the version holds onto the entry: title, user, password, address, notes, own fields, one-time key, passkey, expiry, files, tags, icon, Auto-Type, colors and the data of other programs. The folder stays, because a version remembers one that can be gone by now. The star stays like it: both say where the entry is found, and who wants an old password back does not want to lose it from the favorites. So the list can name the star, and the page never does. A version that differs in nothing else has no button. The marks of FerrisPass stay too: they say something about the entry of today.

- The entry as it is becomes the newest earlier version first, so nothing is lost and the same way leads back. In a list that is full, the version that comes back makes room, with every copy of it, and not the oldest.
- The page says before the click what will change, and when the vault keeps fewer versions than there are, how many go.
- A vault that keeps no earlier versions would lose the entry as it is. The button ends in "…" there, and the first press asks. The answer counts once the question has been on the screen for 300 ms.
- `HistorySeen` is a digest of the entry with all its versions. It is read with the list and compared before anything is written. After a sync or any other change of the entry nothing is written, the list is there anew and says why. A change of another entry disturbs nothing. When only the limit of the vault changes, the page says the new thing, and a press counts once it was there for a moment.
- In the trash the versions can be read. The page says that the entry has to be restored first.
- With a password that comes back, the reminder that the new one still has to be changed somewhere is over.

Return never brings a version back from the list of entries, and a second click of a double click does not press what has just come up under the mouse.

## What it does not do

- A file that comes back is stored once more in the vault, next to the one its version has, until that version goes. The library gives no way to share one.
- No version can be deleted, and two versions cannot be compared side by side.
- The reminder about a password does not come back when bringing back is undone.

## To check on a Mac

1. Change a password twice, open the number under the entry, and open the older version. Its password shows with the eye and covers itself after a minute, and when another app comes to the front.
2. Copy it with its button, close the page: the head of the list counts down, the password of the entry has no tick.
3. Bring it back, open the vault in KeePassXC: the entry has the old password, and its history the one from before on top.
4. Bring back a version with a file and an icon of its own. Both are there in KeePassXC.
5. With VoiceOver: each row is read with its day and what was different, and after opening one the voice is on "Back".
6. Leave the list open on one Mac and change the entry on a second one: the list is there anew after the sync and says so.
7. Set "Maximum history items" to 0 in KeePassXC: the button asks first.
