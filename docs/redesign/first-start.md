# The first start

FerrisPass could not make a vault. Whoever had none needed KeePassXC first. This is what stands behind the pages for that: making a vault, learning its master password, the emergency sheet, opening a file somebody already has, and joining a vault that is shared. The pages themselves are in [start-pages.md](start-pages.md).

## A new vault

`src/keepass/create.rs` makes the file. It is KDBX 4 with AES-256, a recycle bin, and ten earlier versions of an entry up to 6 MiB.

The key takes Argon2id with 64 MiB, 100 passes and 4 lanes. That is about a second on an M3 Pro and two to four on a phone. The memory stays at 64 MiB because the programs that fill in passwords on an iPhone are ended at about 120 MiB. The numbers are fixed. A busy Mac that measured itself would give its vault less.

Nothing is on the disk before the master password was typed once on a page that doesn't show it. Then the file is written next to its place, read back with the password, and put there in one step. A file that is there already is never replaced.

| Where | What happens |
|---|---|
| this Mac | `~/FerrisPass`, which the first vault makes |
| iCloud Drive | the vault is made on this Mac and published, with a copy that stays here. If it cannot be published, there is no vault at all. The choice is there only while iCloud Drive is on |
| another folder | exactly there, and if macOS keeps that folder in iCloud Drive, the way of iCloud Drive |

A name becomes a file name that Finder, iCloud Drive and Windows take. Each thing that can go wrong is its own `CreateError` with its own sentence.

## The master password

Five words from the list of the language, 2048 words each. That is 2^55 possibilities. Each guess moves about 20 GB through memory, so a graphics card with 1000 GB/s tries 50 a second and needs eleven million years for half of them. A thousand cards need eleven thousand. With four words those thousand cards would need six.

The words can be rolled again, and the ones before come back. No word comes up twice in one roll.

A password of your own goes through `judge_master_password`. It says no below 10^11 guesses, sixty years for one card, and it says why. `zxcvbn` alone is not enough: it speaks English only, and it takes four short parts for enough whatever they are. So the judge collects every word, name, year and row in the password itself, from our two word lists, a list of German names, places and everyday words, the rows of the keyboard, the names of the vault and of the person, and from what `zxcvbn` finds. Then it takes the cheapest way to put the password together from them. Letters without their marks, signs for letters, "ue" for "ü", a name written backwards, the same sign after each word or each letter: all of that costs little or nothing, because programs try it. The same goes for what follows by itself once the beginning is known: a part that comes again, days, months and numbers in their order, the columns of the keyboard. A phone number costs its digits and nothing for the signs between them.

How strict it is was measured with made-up passwords, not with single examples. Of 400 made of the own name, a year and a sign none gets in, with another word between them two, of two first names with a year one. Two everyday words with three to six random digits get in about once in twelve times, and those do need more than 10^11 guesses. On the other side, 2 in 10,000 random passwords with 14 signs are refused, one in 300 with 13, about one in 40 with 12 and one in seven with 11.

A word on our lists stands for 2048 guesses, unless it is cheaper for another reason: a name, a place, the name of the vault, a word that everybody takes. "Mark King 1985!" is refused for a Mark King although both words are on the English list. Three words from our lists are never enough, four nearly always are. Five rolled ones passed in each of 100,000 tries, four fail in 6 of 1000. If one of the five is the name of the person as well, nine in ten thousand fail. That matters only for somebody who types them as an own password: rolled words are not judged. What stands between letters that make no word counts like any other sign, so `k9-m2!x7#p4` from a password manager is fine. Passing is no promise that a password is good.

The confirm step asks for the words and doesn't show them. They may stand on paper by then. A space goes to the next field, a wrong word is named by its place, and nothing can be pasted into it.

## What is kept, and when it goes

`src/app/start/flow.rs` is the way from page to page without a window. A random walk through it checks after every step:

- a secret exists only on the pages that need one, and going back to the welcome, choosing a file, a lock and leaving the emergency sheet wipe it;
- there is no file before the confirm step, and one vault at most;
- nothing moves while the vault is being made;
- from everywhere there is a way to the main window.

`src/app/services/first_start.rs` does what the pages ask for. If the window closes or the Mac locks while the vault is being made, the vault is made all the same. It stays locked and is in the list of recent vaults. The page at the end says that it is locked, and its button leads to the lock screen.

## The emergency sheet

One page, A4 or US Letter, in both languages, drawn with CoreGraphics and CoreText into a PDF in memory. The same PDF is saved or handed to the print dialog. The page says that the sheet is there once macOS says that something was printed or saved from that dialog, not when the dialog opens. There is one dialog at a time: AppKit ends the app at the second one. It says where the file is and how to get at it on another Mac or without FerrisPass, and it has an empty field for the master password. The function that draws it has no way to be given one. A vault in iCloud Drive has a second field for the Apple Account, because without that nobody gets at the file.

`emergency_sheet::for_vault` makes the sheet for any vault, so the settings can print it again.

## A file that is there already

It can be chosen, dropped on the window, or opened in the Finder: `.kdbx` is a document type of the app now, as an alternative to the program that has it already. If FerrisPass runs, the running one gets the file.

`incoming::open` decides whom a file belongs to. Until there is a vault, every file is for the window of the first start, also one of another kind. While the vault is made, a file waits and opens in the main window afterwards. From the emergency sheet on, files go to the main window. A vault that is still on its way here from iCloud Drive is not waited for any more as soon as somebody opens another file, goes back or closes the window. That can take minutes, and the main window goes on meanwhile: nothing lies over it. The form of an entry that opens there ends the wait too. If somebody has typed something into one that was open already, it stays, and the vault is in the list.

If the main window is open beside it and has an entry that is not saved, no other vault takes its place before that is settled: the main window comes forward and asks. After "Save" or "Discard" the first start goes on by itself with the vault somebody wanted, unless they have gone to another page meanwhile. "Keep editing" leaves both windows as they are.

A file in iCloud Drive is opened through a copy on this Mac. Opened directly, two Macs would write over each other. A vault that is on the list of recent vaults keeps the way it was opened before.

A file in the older KDBX 3 format opens, and the page says that it can only be read. The file does not say whether it needs a YubiKey, so that is mentioned only after a password did not match.

## Touch ID

A vault made here offers Touch ID on the fifth unlock with the typed password. Whoever unlocks by finger from the first day forgets the words. A file somebody brought along is offered it at once. `made-here.json` counts, with paths and numbers and nothing from inside a vault.

## A shared vault

Somebody pastes a link to a file in SharePoint or OneDrive, signs in to Microsoft with a code, looks at the facts, and types the master password of the vault. Without a link there is a list of the vaults the account can open.

`src/sync/link.rs` reads what was pasted, also inside a sentence of a mail or behind the checking address of Outlook. It says SharePoint or OneDrive and which organization, without asking anybody. A link to a folder or to a document is refused at once. No request ever goes to an address from a link: Microsoft Graph gets the link as text.

**The sign-in goes to the organization of the link.** Until now every sign-in went to `common`, which gives a token for the organization of the account. With that one, nobody who was invited from outside gets to the file. If Microsoft does not know the organization by the name in the address, the sign-in falls back to `common`. The organization is kept in the vault's sync settings, so that a later sign-in and the refresh of the token go there too.

`src/app/start/join.rs` is the way through the pages without a window, and `src/app/services/join.rs` asks Microsoft. The browser opens only on a click. An answer that comes after somebody went back is dropped, and so is a download. A vault that was joined before opens its copy instead of making a second one.

| What stands in the way | Where it leads |
|---|---|
| the organization has to allow the app, or blocks codes | "IT can help here", with a text to copy: the organization, the app ID and the permissions |
| Microsoft refuses, and nobody knows of an organization | what somebody can try: a new code, another account, asking whoever manages the account |
| the account may not open the file | the account that was used, and another one to try |
| the account may not search for files | the link, which works without a search, or another account |
| no vault behind the link | back to the link, with what kind it has to be |
| a vault of the list is gone | the list, which can be asked for again |
| the code ran out | the same page without the code and with a button for a new one. The button works before that as well, and the old code counts no more |
| Microsoft cannot be reached, or is busy | the same page, and it can be tried again. After the sign-in that is the page that looks for the vault, so nobody signs in twice |

An organization, its IT and SharePoint are named only if the link or the account has brought them, or if Microsoft asks for an administrator.

"Is this the right one?" shows the name, the place, the organization, when the file was saved, and the account. Another organization is a sign and a sentence and no barrier.

Whoever sends a link can choose every name in its address except the host. So "the same as your account" and "Your OneDrive" are said only when Microsoft has told which organization is the one of the account: `GET /me/drive` gives the address of its own OneDrive, and the host in it is compared. The permission for files covers that request. If the account has a license for OneDrive and nobody has opened it yet, Microsoft sets it up at this moment. If that is another organization, or for a guest, the page says that it is a different one. For a private account, an account without a OneDrive, and if there is no answer, it names the host and compares nothing. Each time it says when a strange host is fine. An organization with OneDrives in several regions has several hosts, and its files in another region are taken for those of a different one.

The token is in memory while the pages are open, and goes with a lock. A lock also ends a sign-in that somebody is still in the browser for. Every question has a number that only goes up, so no answer from before a lock counts after it. All tests run against a server and a keychain inside the test. A test that asks any other address, or the keychain of macOS, fails.

To check with a real account: what `/me/drive` says for an account at work, a private one and one without a OneDrive, a link from "Copy link" in SharePoint and in OneDrive, one from another organization as a guest, one to a private OneDrive, an organization that has not allowed the app, and whether the list finds anything for a private account.

## What the pages say

The sentences that depend on something come from `src/ui/vm/start.rs` and `src/ui/vm/join.rs`. Names of files, folders, sites and accounts come from outside and can say anything. They lose what turns the line around, are cut after 60 characters, and stand in quotation marks within a sentence. On the paper they are whole.

The tests go through every page with every combination of facts and in both languages: no sentence that is not so, none twice, no empty line, no name without its quotation marks.

## Left to check on a Mac

- the print dialog: printed, cancelled, saved as a PDF from there, and the button pressed twice. And the sheet on paper from an A4 and a Letter printer;
- the name of the Mac on the sheet;
- a `.kdbx` opened in the Finder with FerrisPass running, not running, and with the first start open;
- a file dropped on the window;
- the main window closed with the first start beside it: both go, everything is locked, and a click on the Dock icon brings both back;
- the print dialog: not after Command-Tab to another app, not with the window in the Dock, and not after a lock;
- iCloud Drive: a new vault in it, whether a new folder there counts at once as part of iCloud Drive, and whether the choice goes away when it is switched off;
- the time to unlock a new vault on an iPhone.
