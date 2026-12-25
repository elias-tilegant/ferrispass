# What two copies of a vault ask

The rules under the page "Differences": what counts as a difference between two copies of a vault, what FerrisPass settles by itself and what a person has to answer. There is no page yet. The old conflict screen and the command line work on the same rules. The code is in `src/keepass/merge/`, and what waits for an answer is in `src/app/state/differences.rs`.

## The rules

**What only one side has changed is kept, field by field.** A new password on one Mac and a new note on the other end up in one entry. Both versions stay among the earlier ones, as far as the vault keeps any.

**A field with nothing in it is no field.** A new entry has some in memory, and its file does not keep them. The same goes for a field that is not hidden and has only blanks.

**Who changed what is read from the versions, not from the clocks.** For each field `common.rs` goes back from the current version of one copy to the last one the other copy has as well, by time and by content. The side that has gone on from there has the news. A trimmed list, equal times and an entry that went back to what it held before don't get in its way. If both lists have what the other side holds now, in another order, nothing says which was last: a secret is asked about, and everything else goes by its time.

**A secret is never settled without a word if nobody can tell.** Secrets are the password, the one-time key, a passkey and every hidden field.

- If both sides have changed one, it is asked about, also when both times are known. A user name that differs goes with the question about its password.
- If the two copies have no version in common, the time of the last exchange (`Known::together`) can still say that only one of them has changed since. It is believed if the changed copy still has what the other one holds. If the changed copy has nothing left from before the exchange, only a time is left. That is enough to say that nothing was changed here. It is not enough to say so of the other copy, and the secret is asked about.
- If nobody knows when the last exchange was, such a secret is asked about too. So the first sync after an update can ask, because nobody has written down that time before.
- A secret somebody replaced and brought back counts as changed. If both sides hold the same in the end, nothing is asked.

**Everything else goes by the later time** where both sides have changed it, or where the two copies have no version in common. If no time tells, it is asked about. Tags of both sides are brought together, and the higher counter of a one-time code wins.

**An answer counts everywhere and is not asked for again.** The entry or folder gets a marker, `FerrisPass.Answer.<time>`, with the times of the version that was taken and of the one it was taken against. The latest five stay. They belong to the entry and not to its versions: bringing an earlier version back keeps them, a copy of the entry does not get them. What a rule has settled gets none, such as what `ferrispass-cli` takes without `--ask-all`. If two people have answered one question in two ways, it is asked once more.

**Deletions for good count for what they knew.** A KDBX file keeps only an id and a time of a deletion. So `deleted.rs` writes a marker into the plugin data of the vault, `FerrisPass.Deleted.<id>.<time>`, with the times of the versions and places that were known. The latest 200 stay.

| Here | Deleted for good on the other side |
|---|---|
| nothing the deletion did not know | is deleted, whatever its time says |
| changed | asked. "Delete" means the trash |
| moved to another folder, or taken out of the trash | asked, and the question says that it is in another folder now |
| in the trash, with a version the deletion did not know | stays in the trash. `FerrisPass.Stayed.<time of the deletion>` says so to the others |
| in the trash, nothing new | is deleted |
| a question about it is still open | asked |

**An entry that ends up in the trash** is asked about less. If both sides have changed a password in it and the versions leave no doubt which one was set later, that one stands, whoever has thrown the entry away. The other one is an earlier version. They leave a doubt if nothing shows what was there before the later one, if the versions both sides had in common have made room, if somebody has set one of the two twice, before and after the other one, or if a time is missing, far ahead or out of order. An answer leaves one too: what somebody has kept was there before, and the answer does not say since when. Then it is asked about, and so it is if the other password would be gone. Everything that is no secret goes with the side that has the later time. If somebody has taken the entry out again, if its folder is asked about, or if only one side has that folder in the trash, it is asked about like any other.

There is one more question about something in the trash: somebody has kept an entry in spite of a deletion, and somebody else has agreed to that deletion and has it in the trash. Those are two opposite answers.

An entry without a time is never one the deletion knew. A change in the second of a move does not count as that move, and the other way round.

A folder has no earlier versions. A deletion knew where it is if it knew a later place of it. Of an entry the deletion names the places it knew, each with its time. Neither counts if the clock that dated the last place was ahead: somebody can have moved it since then, with a time that is earlier. An entry that was deleted in a folder in the trash is asked about if that folder is somewhere else here, unless its times say for certain that the trash came later.

What somebody sees of this: an entry that was deleted for good elsewhere can still be in the trash here, because this Mac had a version the other one had never seen.

**The folder an entry is in** has a time of its own, and the earlier versions keep the times of the moves before. A move that knows the other one wins, and only the folder is asked about if only that is open. If an entry is in the trash on one side and nothing tells which move was last, it stays where it can be seen.

**What is settled without a person gets its time from the two versions**, never from the clock. A time more than ten minutes ahead is not taken over as long as one of the two versions has another one. Two Macs that settle the same thing on different days come to the same version and have nothing to send each other.

**A question stays open until somebody answers it.** `Known` holds the ids of open questions. A star, another icon or another folder on the entry in question does not settle it. If its folder is asked about and somebody moves it, the question is the same with the new folder.

**When both were last the same is noted with the sync**, in `last_exchange` of its settings: the time, and what is asked about by then, as ids with a letter for the content, the place or a deletion. The time is about one file, the one of `uploaded_local_revision`, and counts only while the open vault goes on from that very file by changes of its own. If something else comes in, such as what another program has written into the file, it brings older times along that the cloud has never heard of. Then the time says nothing until the next sync. The same happens if the clock of this Mac is set back while the vault is open, by a second or by an hour: what is changed next could look older than the file. If the clock was wrong before that and the vault is opened again, the time of opening counts, as long as it is the earlier one. FerrisPass 0.9.6 leaves `last_exchange` out when it writes the settings. Without it somebody is asked more often, and nothing is decided wrongly.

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
| `diff`, `apply_picks` | the same for the old conflict screen, whose rows hold only what the answer decides. It cannot show a deletion, so the entry stays |

What the page works with, all on the state of the app:

| Name | What it is for |
|---|---|
| `ask_in_the_window()` | the main window has a page for questions. From then on they wait, and nothing opens by itself. Without this call the old conflict screen asks as before |
| `differences(vault)` | the questions with their answers, how many are open, whether they are about the file or the cloud, and how far the save is |
| `answer_difference`, `answer_differences`, `take_back_answer` | one answer, one for several, none after all. The last answer saves. With a `stamp` from before the latest change, an answer does nothing |
| `look_at_differences(vault)` | the page comes up: the two copies are compared once more if the vault has changed |
| `decide_first(entry, then)` | somebody wants to edit an entry in question. `then()` says so on the page, `take_ready` hands it out once their answers are in the file, `forget_then` drops it. It is dropped as well if they edit another entry, or if the questions go in any other way |
| `retry_differences`, `take_settled` | another try if the save fails, and what has been decided since the last time |

An answer to several leaves out what one of the two answers would take away for good, such as a folder's name or a deletion. Those are asked about one by one.

While a question about the cloud is open, saves go on, and each one compares again. An answer stays if neither side has anything else in what it decides. The timer sends nothing, and looks only at a copy that is another one than before. A question about the file comes first: a vault that cannot be saved has nothing to send. An answer about the file says nothing about the cloud, and the other way round.

If another copy takes the place of the one in question and cannot be opened or merged, the questions go, and the save or the sync says why. The same happens if the merge fails after the last answer. The next try compares again.

No type prints a value or its length. Texts out of the vault are wiped when they are dropped, and hidden ones say that they are.

## Limits

The random test (`src/keepass/merge/random.rs`) lets two or three Macs change one vault, sync, answer and go wrong in 14,000 made-up stories, and holds the outcome against a list of what really happened. For every password that is lost in a merge, and for every wrong clock, the reason is taken out and the merge made once more: only if somebody is asked then, or something else comes out, it counts as the reason. For the other two ways a password can go, the limit or 0.9 is taken out. So is 0.9 wherever it has put something older on top: these rules in its place leave nothing out of order. For everything else it is read from that list. The numbers in brackets are stories to look at, with `FERRISPASS_RANDOM_SEED`.

### A password can go without a question

**What helps: keep more versions, and update every Mac.** In a merge by these rules a password is lost only in vaults that keep two earlier versions or fewer. With the ten that KeePass and KeePassXC set by themselves it is still among them. The other two ways come at the end.

- **Two changes in one second** (16 stories, among them 427, 1164 and 8258). Times in a KDBX file have no fractions. If one password is changed on two Macs in the same second, an answer about one of the two counts for the other one as well.
- **A Mac that was offline** (2: 8125 and 10540). Somebody changes a password at 10:05 on a Mac without a connection. The other two sync at 10:10, and the first one gets there at 10:20. By its time that change is older than the last exchange, so it looks known. No version is left that says something else.
- **FerrisPass up to 0.9 on one of the Macs** (29, among them 659, 1512 and 4619). It goes by the time, asks nobody and writes no answer down. To the others that looks like a change somebody has made. Two opposite answers, one of them given in 0.9, can end without a question.
- **An answer nobody has given** (9, among them 3341 and 5981). Damaged markers count for nothing. One with times that could be real counts as an answer. Whoever can write that has opened the vault with its password. They could replace the passwords in it as well, and in an entry without versions the old one would be gone too, in every KeePass program.
- **Pushed out later** (18, none of them with ten versions, among them 2026, 2090 and 2500). A full list drops its oldest version, whatever it holds. If one of two passwords stands without a question, in the trash or for one of the reasons above, a later change can push the other one out. Told once more in a vault that keeps all versions, the password is there in every one of these stories.
- **FerrisPass up to 0.9 loses it itself** (14, among them 961, 1265 and 1908). It throws a version away that does not fit any more, and follows a deletion although the entry was changed since. These rules can't bring that back.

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

- A deletion by KeePassXC or by FerrisPass up to 0.9 leaves no record of what was known. It is asked about if the entry was changed after the deletion or after `together`, or if nobody believes the time of the deletion and nobody knows when the last exchange was. Else it goes.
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
