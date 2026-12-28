# What two copies of a vault ask

The rules under the page "Differences": what counts as a difference between two copies of a vault, what FerrisPass settles by itself and what a person has to answer. The command line works on the same rules. The code is in `src/keepass/merge/`, and what waits for an answer is in `src/app/state/differences.rs`. The main window has the page.

## The rules

**What only one side has changed is kept, field by field.** A new password on one Mac and a new note on the other end up in one entry. Both versions stay among the earlier ones, as far as the vault keeps any.

**A field with nothing in it is no field.** A new entry has some in memory, and its file does not keep them. The same goes for a field that is not hidden and has only blanks.

**Who changed what is read from the versions, not from the clocks.** For each field `common.rs` goes back from the current version of one copy to the last one the other copy has as well, by time and by content. The side that has gone on from there has the news. A trimmed list, equal times and an entry that went back to what it held before don't get in its way. If both lists have what the other side holds now, in another order, nothing says which was last: a secret is asked about, and everything else goes by its time.

**A secret is never settled without a word if nobody can tell.** Secrets are the password, the one-time key, a passkey and every hidden field.

- If both sides have changed one, it is asked about, also when both times are known. A user name that differs goes with the question about its password. Whether a field is hidden goes with its value: nobody is asked about that alone once the value is settled.
- If the two copies have no version in common, the time of the last exchange (`Known::together`) can still say that only one of them has changed since. It is believed if the changed copy still has what the other one holds. If the changed copy has nothing left from before the exchange, only a time is left. That is enough to say that nothing was changed here. It is not enough to say so of the other copy, and the secret is asked about.
- If nobody knows when the last exchange was, such a secret is asked about too. So the first sync after an update can ask, because nobody has written down that time before.
- A secret somebody replaced and brought back counts as changed. If both sides hold the same in the end, nothing is asked.

**Everything else goes by the later time** where both sides have changed it, or where the two copies have no version in common. If no time tells, it is asked about. Tags of both sides are brought together, and the higher counter of a one-time code wins.

**An answer counts everywhere and is not asked for again.** The entry or folder gets a marker, `FerrisPass.Answer.<time>`, with the times of the version that was taken and of the one it was taken against. The latest five stay. They belong to the entry and not to its versions: bringing an earlier version back keeps them, a copy of the entry does not get them. What a rule has settled gets none, such as what `ferrispass-cli` takes without `--ask-all`. If two people have answered one question in two ways, it is asked once more. That also holds for an answer given here that the file does not have yet: the other side can hold what it held, and by now somebody has decided so. A setting of the vault gets no marker. Of two answers about one, the later stands.

**An answer that waits is never overruled without a question.** It waits as long as another question is open, and the file does not have it until then. After every comparison `merge/waiting.rs` puts the two copies together, so that everything stays that is asked about, and looks at what has come out. `merge/trial.rs` leaves the entries out that have no part in it, so that this takes no time in a large vault. Where that is not what was said, it is asked once more. That also holds if the other side has forgotten a deletion, or if only a new name would keep a folder. If something was to stay and only its folder was thrown away there, the question is about the folder. If it was put into a folder that was thrown away, the question is about the thing itself, also if somebody is asked about that folder: here nobody can see that it is in there. An answer stops waiting when somebody gives a new one, or when both sides hold the same. Nobody is asked where nothing is left to choose:

- Both sides hold the same by now. Somebody took the version from there, and there somebody has taken the one from here. Or it was to go, and somebody there has kept it where it is.
- It was to stay, and is in the trash there by now. It stays there and is not deleted.
- In the trash the version that somebody took is on top, and the other one stays among the earlier versions.

**Deletions for good count for what they knew.** A KDBX file keeps only an id and a time of a deletion. So `deleted.rs` writes a marker into the plugin data of the vault, `FerrisPass.Deleted.<id>.<time>`, with the times of the versions and places that were known. Of an entry it goes back from the latest version until it has the times of twenty versions or of twenty places. If one of their seconds is both, a change of one Mac and a move of another one, that stands after the word `both`. The latest 200 markers stay. If there are more, those that are more than a day ahead go first: a clock that was wrong would push out every new one with them. It is not less than a day, because on a Mac whose clock is behind the new ones of the others are ahead as well. What the marker does not name was not known, also if it is older than the last exchange: the other file can be an old one that somebody has put back since.

| Here | Deleted for good on the other side |
|---|---|
| nothing the deletion did not know | is deleted, whatever its time says |
| changed | asked. "Delete" means the trash |
| moved to another folder, or taken out of the trash | asked, and the question says that it is in another folder now |
| in the trash, with a version on top that the deletion did not know, or with a password below it | stays in the trash. `FerrisPass.Stayed.<time of the deletion>` says so to the others |
| in the trash, nothing new | is deleted |
| a question about it is still open | asked |

**An entry that ends up in the trash** is asked about less. If both sides have changed a password in it and the versions leave no doubt which one was set later, that one stands, whoever has thrown the entry away. The other one is an earlier version. They leave a doubt if nothing shows what was there before the later one, if the versions both sides had in common have made room, if somebody has set one of the two twice, before and after the other one, or if a time is missing, far ahead or out of order. An answer leaves one too: what somebody has kept was there before, and the answer does not say since when. Then it is asked about, and so it is if the other password would be gone. Everything that is no secret goes with the side that has the later time. If somebody has taken the entry out again, if its folder is asked about, or if only one side has that folder in the trash, it is asked about like any other. If the folder comes out of the trash only with this merge, the entry in it is asked about at the next one.

**What a deletion takes out of the trash** (`unseen.rs`). Nobody is asked in the trash as long as what loses stays among the earlier versions. So a deletion can know the version on top and not the password below it. The entry stays in the trash then, and nobody is asked. That goes for every secret somebody would be asked about elsewhere: the password, the key of the one-time codes, a passkey and each field that is hidden in any of the versions. It is one the deletion knew if an earlier version it names holds the same in the same field. The version on top does not count for that, because two Macs can throw an entry away in one second. So an entry can stay once although nothing would be lost. It does not stay twice: whoever deletes it now has seen everything, and it goes everywhere. If a clock was a day ahead, that is so once its day has come and the Macs have synced.

An entry can have more versions than a marker names. The ones that stand before those in the list count as known, or it would never go. That holds only if every version and every place it names is in this list too. If one is missing, the entry stays, and the next deletion takes it. So in a vault that keeps more than twenty versions, a password nobody has sent can go: if it stands before the twenty latest versions of the Mac that deletes the entry. An earlier version without a time counts as known if that Mac had one too. Then the marker names a 0.

There is one more question about something in the trash: somebody has kept an entry in spite of a deletion, and somebody else has agreed to that deletion and has it in the trash. Those are two opposite answers.

An entry without a time is never one the deletion knew. If one lies in the trash, because another program has put it there like that, it stays after every deletion. Taking it out of the trash gives it a time. Once every Mac has it with that, deleting it again gets rid of it. A Mac that still has it without one would bring it back. A change in the second of a move does not count as that move, and the other way round. FerrisPass makes a version of a move, so a deletion can name one second as a version and as a move. A version of that second that was put where it is before that is another one, and not known. One that was put there later can be the same: KeePassXC moves an entry without a version. If the Mac that deletes the entry has a change of that second as well, the marker says so with `both`. Without the word it would not know a version of its own, and the entry would come back out of the trash after every deletion. The word counts only for a second the marker names as a version. The price is that a change of a third Mac in exactly that second counts as known.

Some of these cases ask about something that was known, or leave it in the trash: KeePassXC with a clock that is behind moves an entry and gives it a place older than its version, or a program writes no time for the place. Nothing in the file tells them from a change nobody has heard of, so they stay on that side.

A folder has no earlier versions. A deletion knew where it is if it knew a later place of it. Of an entry the deletion names the places it knew, each with its time. Neither counts if the clock that dated the last place was ahead: somebody can have moved it since then, with a time that is earlier. An entry that was deleted in a folder in the trash is asked about if that folder is somewhere else here, unless its times say for certain that the trash came later.

What somebody sees of this: an entry that was deleted for good elsewhere can still be in the trash here, because this Mac had a version or a password the other one had never seen.

**The folder an entry is in** has a time of its own, and the earlier versions keep the times of the moves before. A move that knows the other one wins, and only the folder is asked about if only that is open. If an entry is in the trash on one side and nothing tells which move was last, it stays where it can be seen.

**What is settled without a person gets its time from the two versions**, never from the clock. A time more than ten minutes ahead is not taken over as long as one of the two versions has another one. Two Macs that settle the same thing on different days come to the same version and have nothing to send each other.

**A question stays open until somebody answers it.** `Known` holds the ids of open questions. A star, another icon or another folder on the entry in question does not settle it. If its folder is asked about and somebody moves it, the question is the same with the new folder.

**When both were last the same is noted with the sync**, in `last_exchange` of its settings: the time, and what is asked about by then, as ids with a letter for the content, the place or a deletion. The time is about one file, the one of `uploaded_local_revision`, and counts only while the open vault goes on from that very file by changes of its own. If something else comes in, such as what another program has written into the file, it brings older times along that the cloud has never heard of. Then the time says nothing until the next sync. The same happens if the clock of this Mac is set back while the vault is open, by a second or by an hour: what is changed next could look older than the file. If the vault is opened while the clock is behind, the time it was opened counts, since that is the earlier one. With an account that may only read, the vault can hold all that is there and changes of its own that never got there. The two are not the same then, and no time is noted. FerrisPass 0.9.6 leaves `last_exchange` out when it writes the settings. Without it somebody is asked more often, and nothing is decided wrongly.

No marker holds a title, a value or a digest of a value. Versions of FerrisPass up to 0.9 carry the markers along and ignore them, and other programs keep them as plugin data.

## For the state and the page

| Name | What it is for |
|---|---|
| `compare(local, remote, &Known)` | the report. `Known` has when the two copies were last the same, and the questions that are still open |
| `ConflictReport::questions()` | one `Question` per entry, folder and setting |
| `Question` | the name, the folders above it, the reason and the times for the content and for the folder, `differences` with only what the answer decides, `settled` with everything else as it is going to be, whether the other version stays among the earlier ones, and a deletion with both times |
| `Question::kind`, `later`, `changed_since` | a secret or something else; the side with the later time; which side has changed since an earlier question |
| `Answers` | one side per question. `missing` says what is still open |
| `apply(local, remote, &Answers, &report)` | merges, or refuses with `Unanswered` while an answer is missing. Neither copy is touched then |
| `diff`, `apply_picks` | the same with one side for each entry, for the command line. It has no question about a deletion, so the entry stays |

What the page works with, all on the state of the app:

| Name | What it is for |
|---|---|
| `differences(vault)` | the questions with their answers, how many are open, whether they are about the file or the cloud, and how far the save is |
| `answer_difference`, `answer_differences`, `take_back_answer` | one answer, one for several, none after all. The last answer saves. With a `stamp` from before the latest change, an answer does nothing |
| `look_at_differences(vault)` | the page comes up: the two copies are compared once more if the vault has changed |
| `decide_first(entry, then)` | somebody wants to edit an entry in question. `then()` says so on the page, `take_ready` hands it out once their answers are in the file, `forget_then` drops it. If something else has settled it since, they can edit at once. It is dropped as well if they edit another entry, or if the question goes in any other way |
| `retry_differences`, `take_settled` | another try if the save fails, and what has been decided since the last time |

An answer to several leaves out what one of the two answers would take away for good, such as a folder's name or a deletion. Those are asked about one by one.

While a question about the cloud is open, saves go on, and each one compares again. An answer stays if neither side has anything else in what it decides, and nobody has decided it there since. The timer sends nothing, and looks only at a copy that is another one than before. A question about the file comes first: a vault that cannot be saved has nothing to send. If one about the cloud was open by then, it comes back after that with the answers that waited. An answer about the file says nothing about the cloud, and the other way round.

If another copy takes the place of the one in question and cannot be opened or merged, the questions go, and the save or the sync says why. The same happens if the merge fails after the last answer. The next try compares again.

What becomes of a question about the cloud if something happens to the copy it is about:

| What happens | The page | The row in the settings | An answer |
|---|---|---|---|
| The account no longer gets to the file | keeps the question | says that the account has no access | goes into the vault and its file. It goes up once the account gets there again |
| The file is gone | keeps the question | says that the file is not there | the same |
| A damaged copy comes | the question goes | says that the vault does not sync | does nothing. It is asked again when a good copy is there |
| An older copy comes that has nothing against the change here | the question goes | as after every sync | does nothing. The change here counts |

An answer that still waits for another question stays with that question. If the other one settles itself, the answer goes into the vault. After a damaged copy it is asked for again, and so it is after an older one if nobody has the version any more that was taken. If a question is still open when the file is back, the row leads to it again. With an account that may only read, an answer stays on this Mac as every other change does, and the row says so. Once an upload was refused, the page no longer says that an answer is saved for everyone. The tests are in `may_only_read/tests/in_the_window.rs`.

If a merge settles everything that was asked, the page ends at once, and the merge is on its way into the file. It is given up if somebody edits the vault meanwhile, and one with the file also if it cannot be saved. So what was asked and answered stays known until the vault has that merge, and the next comparison goes on from there. A merge with the file says nothing about the cloud, and the other way round. Without that, an answer that waited would be lost if a third Mac decides otherwise just then.

No type prints a value or its length. Texts out of the vault are wiped when they are dropped, and hidden ones say that they are.

## The list in the window

"Differences" is a page of the main window that is no place, like "Security" (`src/ui/vm/main/differences/list.rs`). A row stands for an entry, a folder or a setting. An entry this Mac has deleted has a row too, and two of the same name say which folder they are in.

The key of a row is that of no entry, also where the row is about one. So no key, no menu and no command of the menu bar does anything to an entry from here. One row is selected, apart from the two pages about all of them: first the one nobody has answered, and when it goes away the one next to it. Without a question the page ends.

## The ways to it

- "Differences" in the sidebar, above "Security", with how many are open. The row is there only while there is a question, and stays without a number until the answers are saved. It leads to the first open one. If the last question goes by itself while an answer still waits, the row and the page go at once. Only the foot of the sidebar says then that something is being saved.
- A line on the page of an entry that is one of them. It says what the other side has and that the page shows the values of this side, and "Look at it" leads to that question. Once there is an answer it says that nothing is saved yet. The line takes the place of the date of a password and of what a new password has left to do. A save that failed comes before it, unless both sides having changed is the reason. The words are in `src/ui/vm/main/differences/at_the_entry.rs`.

- Whatever says that nothing is saved because both sides have changed the same: the line above the list, the foot of the sidebar, the page of another entry and the bar of the form. On the page itself that line is gone, since the page says why. It is gone there for any reason once the last answer could not be saved. The form saves what was typed since then first. All of them ask `AppState::trouble_to_say`, and so do "Security", "When someone leaves" and the lock screen that waits. It speaks of the two versions only while there is something to choose, or once a save has ended with them. While a save puts both together, the foot says "Saving…". Quitting and the lock still count the vault as not saved then.
- The foot of the sidebar while the sync waits for the answers. It says "Sync is waiting", and nothing is wrong.
- The settings and the window that connects a vault. They bring the vault to the front and its questions with it. In the sidebar a vault behind the one that is shown has the sign that somebody has to do something.

Nothing opens the page by itself. So every text that says what to do about it names the page as the sidebar does, in the settings and on the lock screen too.

A new master password does not wait for an answer. That change fails, and the settings say where to decide first.

## The page about one question

On the right stands what differs, one side above the other: this Mac first, then where the vault comes from. The other side has the name of its place, as in the settings: a file in somebody's own OneDrive is never said to be in SharePoint. The two answers come next, with what happens to the side nobody takes, and then what stays the same either way. When not everything fits, the answers and "Later" stay in view and the rest scrolls. `src/ui/vm/main/differences.rs` says what the page says, `src/ui/windows/main/differences.rs` how it looks and `src/ui/windows/main/decide.rs` what a press does.

**Secrets.** Both sides are covered. Each has its own eye, so both can show at once, for 60 seconds like the password of an entry. A press reads the value out of the question for one frame or for one copy, and the page keeps none. Another question, a search, "Later", a dialog, another app in front and the lock cover both. So does a sync that brings another secret for one side. The page looks the same with it, and it is another question all the same: it begins at its top, all of it has to be seen again, no line speaks of the copy of the old value, and a copy that waits for the next one-time code ends. A question stays the same one while neither side has changed what is asked (`Question::fingerprint`) and the folder, the deletion and what can be lost are what they were. What only stands beside it, such as a star, makes no other question. A one-time code never shows its digits. It is covered with the ring beside it, a copy takes the code of the moment, and nothing on the page gives out its key.

**Copying** works as on the page of an entry, with the same time until it is cleared. It is called after its side, "Password from iCloud Drive", because the head of the list can still say it when another question is on the page. It does not count as using the entry.

**An answer** counts after the question has stood there for 300 ms, also when somebody chose it by hand. Nobody has read it before that, and the second half of a double click must not answer the next one. When a side changes meanwhile, a press that was on its way does nothing. Where one of the two sides would be gone, the answers wait until the end of the page was on the screen once. "3 more" above them and a press on an answer that waits go on by what can be read above the answers, less a line, so nothing on the way is left out. Whoever scrolls past something without reading it has decided so. The 300 ms begin again when the answers stop waiting, so a double click never answers. When "3 more" goes while the keyboard is on it, the first answer has the keyboard, and the 300 ms begin again there too: a second press of the space bar was still for "3 more". It makes no difference which answer was given before. An answer can be changed until the last one is given. Up to then it is only marked, and nothing is written.

Below an answer that was given a button leads on to the next question without one, first down the list and then from its top. The keyboard is on the row of that question, so nobody presses an answer there without having looked. When every question has an answer the button is gone.

**The last answer saves.** Until the file has all of them the page stays, and nothing on it can be answered. If that fails, the reason stands above the question, with "Save again" where one more try can help. If the two copies can't be put together after all, the questions go, and the window says what the save or the sync says.

**"All decided"** says that the file has the answers, with a row for each of them (`src/ui/vm/main/differences/decided.rs`). A row leads to its entry or folder. One of a setting, or of something that is deleted, leads nowhere, so nothing happens under the pointer there. The button leads to the only entry, wherever the answer has put it, or to all of them, and Escape to where somebody came from. During a search nothing comes up, and the page is there afterwards. The page comes up by itself, so a press counts after 300 ms here too.

**Editing an entry in question.** ⌘E and "Change password" lead to the question first, and the page says so. Once every question has an answer and the file has them, the form opens by itself, where they wanted to begin. "Later", Escape and another place take that back. If somebody searches at that moment, writes the name of a folder or reads what is new, no form opens. The star, the folder, the icon and the trash ask nothing.

A sentence warns of the other side only where it would be gone. A setting can be set again at any time, so nothing is said about its other value. If fewer earlier versions per entry would delete some, that is said, and so it is for data of another program, which nobody can type in again.

**Leaving.** "Later" and Escape go back to where somebody came from, with the search and the entry they had. A click on "Later" counts after 300 ms too, since "Back" of the page for all of them stands in the same place. Another question begins at the top of its page. If the question on the page goes away by itself, by a sync for instance, the keyboard goes to the list and not to the next question's buttons. Most of them are the same ones for every question, so nothing else would take the keyboard away from them.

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

The page is only about open entries where the other side stays among the earlier versions, whichever side somebody takes. So it leaves out folders and settings, an entry that one side has deleted or that lies in two folders, and one whose vault keeps too few versions. It names what it leaves out, and those are asked about one by one. Where there is no room for that over the answers, "Read on" stands on the line and leads there. An answer that was given before stays.

"Back", Escape and a row in the list lead back to the single questions. While the page is there the verb is marked and does nothing. The page ends by itself when fewer than two entries are left for it, and it is never the first thing somebody sees: a lock, another place and a second visit begin with a question, or with the page below.

Under the list stands what waits while something is open: until somebody decides, the vault does not sync.

## A hundred entries and more

After an old backup was brought back, or with a clock that is far off, hundreds of entries can differ, and only a few of them in something that matters. So with a hundred open entries and more the place begins with a page about all of them: how many differ, how many of those somebody has to look at, how many there are of each kind, and one verb. It answers nothing, and no row is marked beside it. The model is in `src/ui/vm/main/differences/many.rs`, the page in `src/ui/windows/main/many.rs`.

- **A few secrets come first.** With up to 20 of them the verb leads to the first one, and "All at once…" is not offered until each has an answer. From one of them it goes on to the next one, and back to those somebody has left out. After them comes what no single answer can be about, and last the one answer for the rest. A detail that somebody has picked in the list goes on to the next open one. From then on the verb over the list says "The rest at once…", since that page leaves the answers to the secrets as they are.
- **With more than 20, or with none,** one answer for all is there from the start. The verb leads to its page, which says how many passwords it is about. Nobody looks at three hundred of them one by one, and whichever side somebody takes, the other one stays among the earlier versions.
- **What no single answer can be about,** a deleted entry for instance, is called by its name. It counts for what somebody has to look at, and so do folders and settings of the vault. With one of them among the open ones the title speaks of differences and not of entries.
- **"Why so many"** stands there only if one reason is true for all: times in the future, no times, or the same time on both sides.
- **Where an entry leads here,** its question comes up and not this page. Once somebody has picked a row, the page is there again with the next visit. It is not there if no two entries are left for one answer.

Return does what the verb says, and counts after 300 ms like everything on these pages.

## Limits

The random test (`src/keepass/merge/random.rs`) lets two or three Macs change one vault, sync, answer and go wrong in 14,000 made-up stories, and holds the outcome against a list of what really happened. For every password that is lost in a merge, and for every wrong clock, the reason is taken out and the merge made once more: only if somebody is asked then, or something else comes out, it counts as the reason. For the other two ways a password can go, the limit or 0.9 is taken out. So is 0.9 wherever it has put something older on top: these rules in its place leave nothing out of order. For everything else it is read from that list. The numbers in brackets are stories to look at, with `FERRISPASS_RANDOM_SEED`.

In 14,000 other stories (`random/elsewhere.rs`) a program such as KeePassXC has the file as well. It changes an old copy without a connection and puts that in place of the one in the cloud. What this brings up stands under "What the files cannot say".

### A password can go without a question

**What helps: keep more versions, and update every Mac.** In the 14,000 stories in which every device runs FerrisPass, a merge by these rules loses a password only in vaults that keep two earlier versions or fewer. With more versions it still can if two things happen in one second. With the ten that KeePass and KeePassXC set by themselves it is still among them. The other two ways come at the end.

- **Two changes in one second** (14 stories, among them 427, 1164 and 8258). Times in a KDBX file have no fractions. If one password is changed on two Macs in the same second, an answer about one of the two counts for the other one as well. Two Macs are enough if one of them deletes the entry: somebody edits it there in the very second in which its password is changed on the other one, and deletes it for good before the two sync. The deletion names that second, so it seems to know both. The 14,000 stories have none of that. In a trial with two Macs whose clocks agree to the second and ten versions, where one step in seven comes in the second of the one before, it is 8 of 14,000, with the entries that went out of the trash. Nothing in the file tells two edits of one second apart. If the other Mac has only moved the entry or thrown it away in that second, the time of the move does, and somebody is asked or the entry stays. With clocks that are seconds or minutes apart it was none. By hand nobody does that alone. Two people with one vault can, by chance.
- **A Mac that was offline** (2: 8125 and 10540). Somebody changes a password at 10:05 on a Mac without a connection. The other two sync at 10:10, and the first one gets there at 10:20. By its time that change is older than the last exchange, so it looks known. No version is left that says something else.
- **FerrisPass up to 0.9 on one of the Macs** (29, among them 659, 1512 and 2176). It goes by the time, asks nobody and writes no answer down. To the others that looks like a change somebody has made. Two opposite answers, one of them given in 0.9, can end without a question.
- **An answer nobody has given** (9, among them 3341 and 5981). Damaged markers count for nothing. One with times that could be real counts as an answer. Whoever can write that has opened the vault with its password. They could replace the passwords in it as well, and in an entry without versions the old one would be gone too, in every KeePass program.
- **Pushed out later** (14, none of them with ten versions, among them 2090, 2541 and 4333). A full list drops its oldest version, whatever it holds. If one of two passwords stands without a question, in the trash or for one of the reasons above, a later change can push the other one out. Told once more in a vault that keeps all versions, the password is there in every one of these stories.
- **FerrisPass up to 0.9 loses it itself** (13, among them 961, 1265 and 1908). It throws a version away that does not fit any more, and follows a deletion although the entry was changed since. These rules can't bring that back.

The stories in which an answer waits (`random/waiting.rs`) are held against that list only on the Mac it waits on. In a trial that looked at the other Macs as well, a password went in three of these 14,000:

- 904: one second again, with ten versions and three devices. The entry goes into the trash on one in the second in which another one changes a PIN. The answer about that PIN counts for the entry in the trash as well. With two Macs this has not come up in 28,000 stories.
- 6829: nobody loses anything. Somebody goes back to the password both had, and somebody else replaces that one, with it on the screen. Only the test takes it for a new one.
- 4320: 0.9, in a vault that keeps no versions. The entry was moved before somebody answered, so the answer names the time of the move. 0.9 then puts an older version back. To a third Mac that has not heard of the move it looks as if only its own password was new.

In two more nobody is asked, and both passwords are there. In 1526 two people have answered in two ways, and their answers do not name the same two versions. In 3133 the entry is in the trash on both sides.

### Somebody is asked once too often

- The vault keeps few versions, or none. Then a question that was answered on one Mac can come up on the next one, or one that the versions had settled. If the Macs know when their last exchange was, three of four questions about a password would not have to be asked with no versions, one of nine with ten, and one of 13 with all of them. The question says beforehand if the other version is not going to stay.
- Two people give the same answer without knowing of each other, and one of them changes the password again before they sync. The two answers have two times, so it looks as if both had changed it.
- An entry keeps its latest five answers. Two Macs that go on answering one question in two ways get asked again (1688).
- By its time, a version of another Mac can stand between two that hold the same password. Then it looks as if somebody had replaced that one and brought it back (8776).
- A merge that was settled without a person can get two times on two Macs, if one of them does not believe the clock of the other. Then nothing says that it is one version. A time that did not depend on that would either hand on a date years ahead, or make the later change look like the older one.
- The first sync after an update from 0.9 asks about a password if the versions do not say who has changed it. Nobody has written down before when the last exchange was.
- If a clock a day ahead has put the versions of one of the two lists into another order, the lists contradict each other (992, 3952, 12496).
- In 2 of the 14,000 stories (7733 and 13218), both with a clock a day ahead, the test could not prove which of these reasons it is.

### Something else than the latest can be on top

Nothing is lost by these. The other one is among the earlier versions, as far as the vault keeps any.

- A note, a website or a title goes by the later time if the versions that would say more had to make room (1, 11, 23). The same happens if a version of a third Mac stands in between (360, 1998, 2532).
- After two equal answers of two people a user name that was changed since then goes by the later time as well. That can be the time of the other answer.
- A clock a day ahead: nobody believes its times, so what was done there last can count for less than it should (250, 1960, 2038). Two Macs can hold two contents, or send each other the same again and again, until that day has come (252, 1600). Then they come to rest.
- 0.9 puts two copies together by their times alone (346, 505).
- An answer nobody has given can put an older password on top, and the next Mac hands that on (7453).
- What was replaced and brought back again, while a version that was made without knowing of it stands behind (415, 585).
- Folders and settings have no earlier versions in a KDBX file. They go by their time, as before, and a folder by the answers about it.

### What the files cannot say

- A deletion by KeePassXC or by FerrisPass up to 0.9 leaves no record of what was known. It is asked about if the entry was changed after `together` or after the deletion, or if `together` is not known and nobody believes the time of the deletion. Else the entry goes, and out of the trash it takes along a password below the version on top that the other program has never seen. One that was only moved after the deletion stays where it is, and nobody is asked. A deletion whose marker has made room for 200 later ones counts the same.
- A file from before the last exchange is put back, by another program or out of a backup. A deletion in it that has no marker takes along what was changed before that deletion, also if the program did not know the change. And the time of the last exchange is not true of such a file: it can make a password look known that is not. In 10 of the 14,000 stories with such a program that has lost a password (among them 1124, 2551 and 3084), all with two earlier versions or fewer.
- The entry is changed on two devices in one second, and one of them deletes it for good. That is 3 of the 14,000 stories with such a program (5617, 8075 and 12051), and it does not depend on how many versions the vault keeps.
- An entry was changed more often than the vault keeps versions and then deleted, all between two syncs. The marker names none of the versions the other Mac has, so that one asks. If a whole folder was deleted like that, it asks about each such entry.
- A clock a day ahead throws a folder or an entry away and empties the trash, and another Mac has moved it before. Until that day has come this is asked about. After it nothing in the two files says that the clock was wrong. The folder goes, with the entries nobody has changed.
- A program that drops plugin data drops the markers too. Then an answer is a change like any other.
- Two deletions of one entry in one second leave one record.

### A prepared file

- Many fields, versions, settings or icons take as long as they are many. Many attachments on one entry take longer: the library looks for a free number from the first one on for each of them. And one attachment under many names is copied once for each name while a merge is worked out. In the result it is one again.

## To check on a Mac

1. Change the same password on two Macs, one after the other without a sync in between, and sync both. The second one asks and shows only the password. After the answer the other password is among the earlier versions.
2. Change the password on one and the notes on the other. Nobody asks, and both Macs have both.
3. Delete an entry for good on one Mac and change it on the other. The entry is there on both after a sync.
4. Open such a vault in KeePassXC: the markers are listed in the plugin data of the database settings, and KeePassXC saves the vault without touching them.
5. Let KeePassXC change the password of an entry while its form is open here, change it here too and save. The form says that it is not saved, "Choose…" leads to "Differences", and after the answer KeePassXC shows what was taken.
6. Do the same with another vault in front, and with the settings in front. Nothing opens by itself, and "Choose…" in the settings brings the main window forward with the question.
7. With two different passwords on the page and the keyboard in the list, press ⇧⌘C and ⌘E. Nothing is copied or opened, and both are gray in the menu bar. macOS may beep, as with any key whose command is gray.
