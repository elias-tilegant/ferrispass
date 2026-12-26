# New in this version

After an update the sidebar has one quiet line, "New in version 1.0". It leads to a page that says what is different, what is left to do and what is new. The same page describes an update that is not installed yet.

| Where | What |
|---|---|
| `news/` | the words of each version, in English and German. [Its README](../../news/README.md) says how to write them |
| `src/news/words.rs` | reads them, from the app itself and from the signed manifest |
| `src/news/page.rs` | which of them one person gets |
| `src/news/greeting.rs` | when the line comes and goes, and what is remembered |
| `src/news/offer.rs` | the state of an update |
| `src/app/state/news.rs` | what the open vaults say, and when the state of the app tells the line something |
| `src/ui/vm/news.rs`, `locales/news.yml` | the page and the line in words |
| `src/ui/ds/components/news/` | the parts of the page |
| `src/ui/windows/news.rs`, `news/sheet.rs` | the page put together, its keys and what its buttons do |
| `src/ui/windows/main/whats_new.rs` | the page in the main window, and the way back |
| `src/ui/legacy/shell/news.rs` | who gets it where: the open vault, or the page alone while everything is locked |
| `scripts/news-for-update.sh` | puts the words of the last versions into `update.json` |

## Who reads what

It goes by the last version a vault was unlocked with on this Mac.

| Before | The page |
|---|---|
| none | "This is the version you started with." Then what FerrisPass can do, and nothing about what was repaired or works differently |
| 0.9, which did not write itself down | what is true for everybody who comes from 0.9 |
| nobody knows: an older version was put back, or the file cannot be read | the words of this version alone, and nothing of what is only said to those from 0.9 |
| the version right before | the words of this version |
| an older one | the words of all versions since, oldest first. The same thing to do is there once, and of two sentences about one shortcut the newer one counts |

- What the head says follows from what this reader gets of the version: a security hole, something to do, something that works differently, or none of it. Only the last one says "There is nothing for you to do."
- A row can have conditions, such as a trash in one of the open vaults. While everything is locked nobody knows, so it is left out, and so are the buttons.
- What the open vaults say takes a look at all their entries. They are asked when the page opens and when another vault opens or goes, not for each bit of a download.
- What is on offer is described in the same way, from this version to the one on offer. Somebody who skipped a version learns that it closed a security hole too.

## The line

- It comes with the first unlock after an update. It goes when the page was opened, with its ×, after seven days, or when there is a newer version. For the same version it does not come back, also not after going back to an older one and coming again. A version that was only started, and in which nobody unlocked a vault, does not count.
- A clock that is set back by more than a day ends it. Otherwise it could stay for years.
- While its page is open it stays, as the chosen place, also when an update turns up. Locking closes the page.
- "Update not installed" leads to the page with the reason and another try. Its sign is the triangle of an open security hole in the color of "Not saved", not red: the version from before still runs.
- A new installation has no line. Nor has a test build nobody has written words for. That one leaves no trace either, so whoever starts with such a build and installs a release later counts as coming from 0.9. They read too much, once.

`version-seen.json` in the folder of the settings has the version that runs, the one before, the first unlock and whether the line is over. It is no part of `settings.json`: FerrisPass 0.9 writes that file with only the fields it knows, so trying the old version once would bring the line back. If the file cannot be written, the line does not come. It would be there every day. A file that cannot be read counts as "nobody knows which version was here", without a line.

## The page in the window

- It takes the place of the list and the entry. The sidebar stays, and the line is the chosen place. Opened from the menu without a line, no place is.
- It changes nothing of what was there. "Back" and Escape show the place, the entry, the search and the position again, and the keyboard is where it was. Escape ends whatever lies over the page first.
- An entry is still selected behind it, and nobody sees that. So no key means the entry: nothing is copied, signed in to, deleted or taken back. ⌘N starts an entry that takes neither folder nor title from behind the page. Its form takes the place of the page, and "Cancel" leads to what was behind.
- What leads into the vault closes it: a place, the search, a link, Security, and a word in the head of the list, such as why something could not be done. That a vault is not saved stands in the foot of the sidebar meanwhile.
- While everything is locked the page stands alone in the window, without the buttons that need a vault, and "Back" leads to the lock screen. So does a word that the lock screen has to say, such as that a vault has to be unlocked first, or why FerrisPass does not quit yet. Only a change of the look that can be seen says nothing and leaves the page, here and in an open vault. If a vault opens meanwhile, the page moves into it. Locking closes the page.
- Nothing typed goes for it. The form of an entry asks "Save first?", and the page opens once that is answered. A dialog that holds something stays, and the window says that it has to be closed first. While a lock waits for a save, nothing opens.
- It can be asked for from any window and while the main window is hidden.

The column has the measures of an entry, with the sentences on its axis and the labels before it, and stands in the middle of the room that the list and the entry had. The one copper surface is the button for an update that can be installed or started. A version that is running has none. A security hole has a sign and words, never red. The picture of Quick Access shows the shortcut that is set, and none without one. The picture of Security shows made-up entries.

Ferris stands on the line under the head when all is well: with his chest over his head when things have moved, with a broom after small corrections, on his chest for somebody new. He is not there beside a security hole, beside something that could be lost, with an update that is not installed, or for somebody who has something to do. The line begins before him, however wide he is. The words stand in the same place without him, and in a narrow window he is not there. Everybody who comes from 0.9 hears of a closed hole, so nobody from there sees him in 1.0. See [p2-07c-ferris-moments.md](p2-07c-ferris-moments.md).

If an install failed and nobody knows which version is in its place, the page names the copy of the app that was kept. The folder is a hidden one, so "Show in Finder" selects it there. It starts nothing. While the copy is there, the page also says what it is for: if FerrisPass no longer starts, it goes back to its old place. Without the copy there is neither that sentence nor the button. "Try again" is missing, because it could take the copy away. A path breaks only after a slash, and the sentence with it can be selected.

Return installs an update only while the button for it is there and the keyboard is on the page, not on another button, and not for a key that has been held down since before. The button has to have been there for a moment, also on a page that has just opened: whoever presses Return twice on "What's new" in the settings only opens the page. That moment begins again when another window was in front, or something lay over the page. A press counts for the version whose words were on the page. "Restart" has no key, because it locks everything.

## Words from the network

The manifest is signed, and it can still come from a later version that knows more, or be wrong. So:

- A text is shown whole or not at all, and not if it is too long or has something invisible in it. Half a sentence can say the opposite.
- A row with a condition this version does not know is left out.
- A security hole counts even if nothing about it can be read.
- 60 versions are read, although only the last twelve come whole. Of the ones before, `update.json` keeps every security hole and everything that is left to do, so somebody who is 30 versions behind still hears of them. The release stops above 60 versions or 64 KiB; every installed version reads 256 KiB at most.
- No address is taken from there, and nothing in it can keep an update from being installed.

## Tests

`src/news/random_tests.rs` goes through random histories: updates, going back, test builds, unlocks, days that pass, a clock that jumps, a disk that is full, with a diary of its own to compare with. The line comes once for each version and goes for good. Another test makes random versions and readers and holds each sentence on the page against who may read it.

The page is tested in the real main window, with the browser, the clipboard, GitHub and the disk replaced: the way there and back, every key while an entry is behind it, what closes it and what does not, an update that arrives, changes or is withdrawn while it is open. The edges are measured in both languages, both text sizes and four widths. The design gallery has every state under "What's new" and "An update".

## Left before the release

- "Jetzt auf Deutsch" in the head after 0.9 is true once German is switched on (`GERMAN_ENABLED`). Until then only the English sentence is shown.
- `1.0.0.json` gets its date with the version after it.

## Left to check on a Mac

- Update from 0.9.6 to a build of 1.0: the line comes after the first unlock, and `version-seen.json` says `0.9`.
- Install 0.9.6 over it, open it once, and install 1.0 again: no line.
- With VoiceOver: the line says what it opens, the page reads from top to bottom, and the end of a download is said once.
- An update from the page: the button, the bar, the restart.
- An install that cannot be undone: "Show in Finder" opens the hidden folder with the app selected, and does not start it.
- ⌘W, then "What's New" in the menu "Help": the window comes back with the page, and "Back" leads to the lock screen.
