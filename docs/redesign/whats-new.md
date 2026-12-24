# New in this version

After an update the sidebar has one quiet line, "New in version 1.0". It leads to a page that says what is different, what is left to do and what is new. The same page describes an update that is not installed yet. This is what stands under both. The page and the line are not drawn yet.

| Where | What |
|---|---|
| `news/` | the words of each version, in English and German. [Its README](../../news/README.md) says how to write them |
| `src/news/words.rs` | reads them, from the app itself and from the signed manifest |
| `src/news/page.rs` | which of them one person gets |
| `src/news/greeting.rs` | when the line comes and goes, and what is remembered |
| `src/news/offer.rs` | the state of an update |
| `src/app/state/news.rs` | what the open vaults say, and when the state of the app tells the line something |
| `src/ui/vm/news.rs`, `locales/news.yml` | the page and the line in words |
| `scripts/news-for-update.sh` | puts the words of the last versions into `update.json` |

## Who reads what

It goes by the last version a vault was unlocked with on this Mac.

| Before | The page |
|---|---|
| none | "This is the version you started with." Then what FerrisPass can do, and nothing about what was repaired or works differently |
| 0.9, which did not write itself down | what is true for everybody who comes from 0.9 |
| the version right before | the words of this version |
| an older one | the words of all versions since, oldest first. The same thing to do is there once, and of two sentences about one shortcut the newer one counts |

- What the head says follows from what the version has: a security hole, something to do, something that works differently, or none of it. Only the last one says "There is nothing for you to do."
- A row can have conditions, such as a trash in one of the open vaults. While everything is locked nobody knows, so it is left out, and so are the buttons.
- What is on offer is described in the same way, from this version to the one on offer. Somebody who skipped a version learns that it closed a security hole too.

## The line

- It comes with the first unlock after an update. It goes when the page was opened, with its ×, after seven days, or when there is a newer version. For the same version it does not come back, also not after going back to an older one and coming again.
- A clock that is set back by more than a day ends it. Otherwise it could stay for years.
- While its page is open it stays, as the chosen place, also when an update turns up. Locking closes the page.
- A new installation has no line. Nor has a test build nobody has written words for.

`version-seen.json` in the folder of the settings has the version that runs, the one before, the first unlock and whether the line is over. It is no part of `settings.json`: FerrisPass 0.9 writes that file with only the fields it knows, so trying the old version once would bring the line back. If the file cannot be written, the line does not come. It would be there every day. A file that cannot be read counts as "nobody knows which version was here", without a line.

## Words from the network

The manifest is signed, and it can still come from a later version that knows more, or be wrong. So:

- A text is shown whole or not at all, and not if it is too long or has something invisible in it. Half a sentence can say the opposite.
- A row with a condition this version does not know is left out.
- A security hole counts even if nothing about it can be read.
- No address is taken from there, and nothing in it can keep an update from being installed.

## Tests

`src/news/random_tests.rs` goes through random histories: updates, going back, test builds, unlocks, days that pass, a clock that jumps, a disk that is full, with an own diary to compare with. The line comes once for each version and goes for good. Another test makes random versions and readers and holds each sentence on the page against who may read it.

## Left to check on a Mac

- Update from 0.9.6 to a build of 1.0: the line comes after the first unlock, and `version-seen.json` says `unknown`.
- Install 0.9.6 over it, open it once, and install 1.0 again: no line.
