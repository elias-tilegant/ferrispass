# The first start

FerrisPass could not make a vault. Whoever had none needed KeePassXC first. This is what stands behind the pages for that: making a vault, learning its master password, the emergency sheet, and opening a file somebody already has. There are no pages yet. They are drawn on top of the parts below.

## A new vault

`src/keepass/create.rs` makes the file. It is KDBX 4 with AES-256, a recycle bin, and ten earlier versions of an entry up to 6 MiB.

The key takes Argon2id with 64 MiB, 100 passes and 4 lanes. That is about a second on an M3 Pro and two to four on a phone. The memory stays at 64 MiB because the programs that fill in passwords on an iPhone are ended at about 120 MiB. The numbers are fixed. A busy Mac that measured itself would give its vault less.

Nothing is on the disk before the master password was typed once from memory. Then the file is written next to its place, read back with the password, and put there in one step. A file that is there already is never replaced.

| Where | What happens |
|---|---|
| this Mac | `~/FerrisPass`, which the first vault makes |
| iCloud Drive | the vault is made on this Mac and published, with a copy that stays here. If it cannot be published, there is no vault at all. The choice is there only while iCloud Drive is on |
| another folder | exactly there, and if macOS keeps that folder in iCloud Drive, the way of iCloud Drive |

A name becomes a file name that Finder, iCloud Drive and Windows take. Each thing that can go wrong is its own `CreateError` with its own sentence.

## The master password

Five words from the list of the language, 2048 words each. That is 2^55 possibilities. Each guess moves about 20 GB through memory, so a graphics card with 1000 GB/s tries 50 a second and needs eleven million years for half of them. A thousand cards need eleven thousand. With four words those thousand cards would need six.

The words can be rolled again, and the ones before come back.

An own password goes through `judge_master_password`. It says no below 10^11 guesses, sixty years for one card, and it says why. `zxcvbn` speaks English only, so it gets our two word lists, German names, months, places and rows of the keyboard, and the names of the vault and of the person. It also takes four short parts for enough whatever they are. The judge multiplies the parts itself and looks at the words without what stands between them. Passing is no promise that a password is good.

The confirm step asks for the words from memory. A space goes to the next field, a wrong word is named by its place, and nothing can be pasted into it.

## What is kept, and when it goes

`src/app/start/flow.rs` is the way from page to page without a window. A random walk through it checks after every step:

- a secret exists only on the pages that need one, and going back to the welcome, choosing a file, a lock and leaving the emergency sheet wipe it;
- there is no file before the confirm step, and one vault at most;
- nothing moves while the vault is being made;
- from everywhere there is a way to the main window.

`src/app/services/first_start.rs` does what the pages ask for. If the window closes or the Mac locks while the vault is being made, the vault is made all the same. It stays locked and is in the list of recent vaults.

## The emergency sheet

One page, A4 or US Letter, in both languages, drawn with CoreGraphics and CoreText into a PDF in memory. The same PDF is saved or handed to the print dialog. It says where the file is and how to get at it on another Mac or without FerrisPass, and it has an empty field for the master password. The function that draws it has no way to be given one. A vault in iCloud Drive has a second field for the Apple Account, because without that nobody gets at the file.

`emergency_sheet::for_vault` makes the sheet for any vault, so the settings can print it again.

## A file that is there already

It can be chosen, dropped on the window, or opened in the Finder: `.kdbx` is a document type of the app now, as an alternative to the program that has it already. If FerrisPass runs, the running one gets the file.

A file in iCloud Drive is opened through a copy on this Mac. Opened directly, two Macs would write over each other. A vault that is on the list of recent vaults keeps the way it was opened before.

A file in the older KDBX 3 format opens, and the page says that it can only be read. The file does not say whether it needs a YubiKey, so that is mentioned only after a password did not match.

## Touch ID

A vault made here offers Touch ID on the fifth unlock with the typed password. Whoever unlocks by finger from the first day forgets the words. A file somebody brought along is offered it at once. `made-here.json` counts, with paths and numbers and nothing from inside a vault.

## Left to check on a Mac

- the print dialog, and the sheet on paper from an A4 and a Letter printer;
- the name of the Mac on the sheet;
- a `.kdbx` opened in the Finder with FerrisPass running, not running, and with the first start open;
- a file dropped on the window;
- iCloud Drive: a new vault in it, whether a new folder there counts at once as part of iCloud Drive, and whether the choice goes away when it is switched off;
- the time to unlock a new vault on an iPhone.
