# What two copies of a vault ask

The rules under the page "Differences": what counts as a difference between two copies of a vault, what FerrisPass settles by itself and what a person has to answer. The page and the ways to it are there, but nobody sees them yet: the app does not keep the questions, so only a test puts some in. Until then the old conflict screen asks, and it and the command line work on the same rules. The code is in `src/keepass/merge/`.

## The rules

**The last version both had.** `common.rs` looks for it among the current and the earlier versions of both copies, by time and by content. Another order of the earlier versions, a trimmed list, equal times and an entry that went back to what it held before don't get in its way.

- If one copy already knows the version of the other, it wins, whatever the clocks say. That holds for an answer too: a version somebody has decided against does not come back once the time it claims has come. Up to 0.9.6 such a version could lose its time in the file, so it is also recognized by what it holds. A password somebody went back to later is a change and not that version. If two people have answered the same question differently, it is asked once more. An old version that both copies have is not such an answer, wherever it stands in their lists.
- What only one side has changed since then is kept, field by field. A new password on one Mac and a new note on the other end up in one entry. Both versions stay among the earlier ones.
- A password, a one-time key, a passkey or a hidden field that both sides have changed is asked about, also when both times are known. One that somebody replaced and brought back counts as changed. If both sides hold the same in the end, nothing is asked. A user name that differs goes with the question about its password.
- Anything else that both sides have changed goes by the later time. If no time tells, it is asked about. Tags of both sides are brought together.
- If no common version is left, the later time decides as before. The exception is a secret when both sides were changed after the two copies were last the same (`Known::together`): that is asked about.

**Deleted on one side, changed on the other.** This is asked about, and "delete" means the trash. An entry nobody has changed since the deletion knew it is deleted without a question, whatever time it claims. One that lies in the trash on the other side goes by time, without a question either. Taking something out of the trash is a change, also by a program that does not date it and out of a folder that was deleted for good. Any other move goes by its time. A folder somebody has kept stays when it is thrown away again later, also where a third copy still has the old deletion.

A deletion leaves only an id and a time in a KDBX file. So `deleted.rs` writes a marker into the plugin data of the vault for each entry and folder that is deleted for good: `FerrisPass.Deleted.<id>` with the times of the versions that were known. It has no title, no value and no digest of a value. The latest 200 stay. Older versions of FerrisPass carry the markers along and ignore them, and other programs keep them as plugin data.

**The folder an entry is in** has a time of its own, and the earlier versions keep the times of the moves before. So a move that knows the other one wins, and only the folder is asked about if only that is open. If an entry is in the trash on one side and nothing tells which move was last, it stays where it can be seen. Where both sides moved an entry or a folder to the same place, the later time counts for both.

**What is settled without a person gets its time from the two versions**, never from the clock. A time more than ten minutes ahead is not taken over as long as one of the two versions has another one. Two Macs that settle the same thing on different days come to the same version and have nothing to send each other.

## For the state and the page

| Name | What it is for |
|---|---|
| `compare(local, remote, &Known)` | the report. `Known` has when the two copies were last the same, and the questions that are still open |
| `ConflictReport::questions()` | one `Question` per entry, folder and setting |
| `Question` | the name, the folders above it, the reason and the times for the content and for the folder, `differences` with only what the answer decides, `settled` with everything else as it is going to be, whether the other version stays among the earlier ones, and a deletion with both times |
| `Question::kind`, `later`, `changed_since` | a secret or something else; the side with the later time; which side has changed since an earlier question |
| `Answers` | one side per question. `missing` says what is still open |
| `apply(local, remote, &Answers, &report)` | merges, or refuses with `Unanswered` while an answer is missing. Neither copy is touched then |
| `diff`, `apply_picks` | the same for the old conflict screen, whose rows hold only what the answer decides. It cannot show a deletion, so the entry stays |

No type prints a value or its length. Texts out of the vault are wiped when they are dropped, and hidden ones say that they are.

## The list in the window

"Differences" is a page of the main window that is no place, like "Security" (`src/ui/vm/main/differences/list.rs`). A row stands for an entry, a folder or a setting. An entry this Mac has deleted has a row too, and two of the same name say which folder they are in.

The key of a row is that of no entry, also where the row is about one. So no key, no menu and no command of the menu bar does anything to an entry from here. One row is selected, apart from the two pages about all of them: first the one nobody has answered, and when it goes away the one next to it. Without a question the page ends.

## The ways to it

- "Differences" in the sidebar, above "Security", with how many are open. The row is there only while there is a question, and stays without a number until the answers are saved. It leads to the first open one.
- A line on the page of an entry that is one of them. It says what the other side has and that the page shows the values of this side, and "Look at it" leads to that question. Once there is an answer it says that nothing is saved yet. The line takes the place of the date of a password and of what a new password has left to do. A save that failed comes before it, unless both sides having changed is the reason. The words are in `src/ui/vm/main/differences/at_the_entry.rs`.

Nothing opens the page by itself.

## The page about one question

On the right stands what differs, one side above the other: this Mac first, then where the vault comes from. The two answers come next, with what happens to the side nobody takes, and then what stays the same either way. When not everything fits, the answers and "Later" stay in view and the rest scrolls. `src/ui/vm/main/differences.rs` says what the page says, `src/ui/windows/main/differences.rs` how it looks and `src/ui/windows/main/decide.rs` what a press does.

**Secrets.** Both sides are covered. Each has its own eye, so both can show at once, for 60 seconds like the password of an entry. A press reads the value out of the question for one frame or for one copy, and the page keeps none. Another question, a search, "Later", a dialog, another app in front and the lock cover both. So does a sync that brings another secret for one side. The page looks the same with it, and it is another question all the same: it begins at its top, all of it has to be seen again, no line speaks of the copy of the old value, and a copy that waits for the next one-time code ends. A question stays the same one while neither side has changed what is asked (`Question::fingerprint`) and the folder, the deletion and what can be lost are what they were. What only stands beside it, such as a star, makes no other question. A one-time code never shows its digits. It is covered with the ring beside it, a copy takes the code of the moment, and nothing on the page gives out its key.

**Copying** works as on the page of an entry, with the same time until it is cleared. It is called after its side, "Password from iCloud Drive", because the head of the list can still say it when another question is on the page. It does not count as using the entry.

**An answer** counts after the question has stood there for 300 ms, also when somebody chose it by hand. Nobody has read it before that, and the second half of a double click must not answer the next one. When a side changes meanwhile, a press that was on its way does nothing. Where one of the two sides would be gone, the answers wait until the end of the page was on the screen once. "3 more" above them and a press on an answer that waits go on by what can be read above the answers, less a line, so nothing on the way is left out. Whoever scrolls past something without reading it has decided so. The 300 ms begin again when the answers stop waiting, so a double click never answers. When "3 more" goes while the keyboard is on it, the first answer has the keyboard, and the 300 ms begin again there too: a second press of the space bar was still for "3 more". It makes no difference which answer was given before. An answer can be changed. It is only marked for now, and nothing is written.

Below an answer that was given a button leads on to the next question without one, first down the list and then from its top. The keyboard is on the row of that question, so nobody presses an answer there without having looked. When every question has an answer the button is gone.

A sentence warns of the other side only where it would be gone. A setting can be set again at any time, so nothing is said about its other value. If fewer earlier versions per entry would delete some, that is said, and so it is for data of another program, which nobody can type in again.

**Leaving.** "Later" and Escape go back to where somebody came from, with the search and the entry they had. A click on "Later" counts after 300 ms too, since "Back" of the page for all of them stands in the same place. Another question begins at the top of its page. If the question on the page goes away by itself, by a sync for instance, the keyboard goes to the list and not to the next question's buttons.

| Key | Does |
|---|---|
| ↑ ↓ | The next question. The keyboard is in the list |
| Tab | Through the buttons of the page |
| ⌘Y | Shows both passwords for 6 seconds |
| ⌘C | Copies the user, if there is only one |
| ⇧⌘C | Copies the password whose buttons have the keyboard. While none has it, the command is gray, since nothing says which side is meant. With only one password, as of a deleted entry, it copies that one |
| Return | Goes on with the next question, once this one has an answer |
| Esc | Later |

Return never answers from the list. ⌘E, ⌘⌫ and the other keys for an entry do nothing here, and the menu bar shows them gray.

## One answer for all

From two open entries on, "All at once…" stands over the list. It answers nothing. It opens a page with one question for all of them, counts what they are about and marks their rows in the list. The two answers there count after 300 ms, like any other. The model is in `src/ui/vm/main/differences/at_once.rs`, the page in `src/ui/windows/main/at_once.rs`.

The page is only about open entries where the other side stays among the earlier versions, whichever side somebody takes. So it leaves out folders and settings, an entry that one side has deleted or that lies in two folders, and one whose vault keeps too few versions. It names what it leaves out, and those are asked about one by one. An answer that was given before stays.

"Back", Escape and a row in the list lead back to the single questions. While the page is there the verb is marked and does nothing. The page ends by itself when fewer than two entries are left for it, and it is never the first thing somebody sees: a lock, another place and a second visit begin with a question, or with the page below.

Under the list stands what waits while something is open: until somebody decides, the vault does not sync.

## A hundred entries and more

After an old backup was brought back, or with a clock that is far off, hundreds of entries can differ, and only a few of them in something that matters. So with a hundred open entries and more the place begins with a page about all of them: how many differ, how many of those somebody has to look at, how many there are of each kind, and one verb. It answers nothing, and no row is marked beside it. The model is in `src/ui/vm/main/differences/many.rs`, the page in `src/ui/windows/main/many.rs`.

- **A few secrets come first.** With up to 20 of them the verb leads to the first one, and "All at once…" is not offered until each has an answer. From one of them it goes on to the next one, and back to those somebody has left out. After them comes what no single answer can be about, and last the one answer for the rest. A detail that somebody has picked in the list goes on to the next open one. From then on the verb over the list says "The rest at once…", since that page leaves the answers to the secrets as they are.
- **With more than 20, or with none,** one answer for all is there from the start. The verb leads to its page, which says how many passwords it is about. Nobody looks at three hundred of them one by one, and whichever side somebody takes, the other one stays among the earlier versions.
- **What no single answer can be about,** a deleted entry for instance, is called by its name. It counts for what somebody has to look at.
- **"Why so many"** stands there only if one reason is true for all: times in the future, no times, or the same time on both sides.
- **Where an entry leads here,** its question comes up and not this page. Once somebody has picked a row, the page is there again with the next visit. It is not there if no two entries are left for one answer.

Return does what the verb says, and counts after 300 ms like everything on these pages.

## Limits

- `together` is a time on the clock of this Mac. A copy without earlier versions whose clock is wrong can lose a password without a question. So can one whose change was made before the last exchange and arrived after it. With the usual ten earlier versions the versions decide and not the time.
- In a vault that keeps no earlier versions, or only a few, somebody can be asked on the second Mac what they have answered on the first. The same happens with the usual ten if the entry was changed more often than that since. The question says beforehand that the other version is not going to stay. If the clock of one Mac is far ahead, the question can come back and an entry can be in two different folders on two Macs, until that day has come.
- What a Mac with a clock far ahead has done last can count for less than it should, because nobody believes its times. In rare cases a password it has gone back to is only among the earlier versions, without a question, and an entry it has taken out of the trash is deleted all the same. Two Macs can also disagree about the folder of an entry until that day has come.
- In the trash the later of two new passwords is taken without a question. If somebody takes the entry out again, the other one is among the earlier versions.
- Folders and settings have no earlier versions in a KDBX file. They go by their time, as before. An answer about a folder that the other Mac has moved with a clock far ahead holds only until that Mac syncs, and the question comes back until that day has come.
- A deletion by KeePassXC or by FerrisPass up to 0.9 leaves no marker. It is asked about if the entry was changed after the deletion or after `together`.
- FerrisPass up to 0.9 goes on deleting and choosing by time. A question it has settled on one Mac never comes up on the others.
- Times in a KDBX file have no fractions. Two versions of one second, one of them deleted, count as the same one.

## To check on a Mac

1. Change the same password on two Macs, one after the other without a sync in between, and sync both. The second one asks and shows only the password. After the answer the other password is among the earlier versions.
2. Change the password on one and the notes on the other. Nobody asks, and both Macs have both.
3. Delete an entry for good on one Mac and change it on the other. The entry is there on both after a sync.
4. Open such a vault in KeePassXC: the markers are listed in the plugin data of the database settings, and KeePassXC saves the vault without touching them.
5. With two different passwords on the page and the keyboard in the list, press ⇧⌘C and ⌘E. Nothing is copied or opened, and both are gray in the menu bar. macOS may beep, as with any key whose command is gray.
