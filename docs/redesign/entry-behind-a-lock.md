# An entry behind the lock

FerrisPass locks after a few minutes, with the lid and with the Mac's lock screen. Until now that threw away what somebody had typed into an entry and not saved, and a lock they started themselves asked about it first. Now it stays, encrypted and only in memory, and is in the editor again once the vault is unlocked. So no lock has to ask any more.

The seal is `src/keepass/draft_key.rs`, when it is used is `src/app/state/drafts.rs`, and what the window does is `src/ui/windows/main/edit/away.rs`.

## How it is protected

Whoever gets a copy of the memory while the vault is locked can try master passwords on what they find there. They can do that with the vault's file as well, so a draft must not be the cheaper place to try. A key that comes from the master password by a fast way, such as HKDF or SHA-256, would make it exactly that, and what a guess finds is the master password of the whole vault.

1. When an entry is opened to edit it, FerrisPass rolls a random key of 256 bits. It goes into a KDBX file in memory that holds nothing else and has the key and the key derivation settings of the vault. That takes as long as a save, so it runs in the background, once for each unlock. If there is no memory for it, the next try comes by itself after 30 seconds, for as long as the editor is open (`a_key_that_failed_is_tried_again`). The file is KDBX 4 whatever the vault is: an entry of a vault in an older format can be edited too, although FerrisPass cannot write that format.
2. At the lock the form is written into bytes and sealed with the random key by XChaCha20-Poly1305, in place. Then the key and the form are wiped. The small file and the sealed bytes stay.
3. After the unlock the key of the vault opens the small file in the background, whether or not anybody asks for the entry yet. The random key in it opens the draft once the window has room for it. Then both go.

A guess on the small file costs what a guess on the vault's file costs, because the same library checks it with the same settings (`a_guess_costs_what_it_costs_on_the_vault`). When the master password, the key file or the settings change, the old key goes and nothing is sealed with it any more (`the_key_for_the_vault_as_it_was_does_not_stay`). An open editor or a draft that waits gets a new one.

A draft can still wait when that happens, for a free editor or for another draft of the same vault. The random key that was opened for it is kept with the number of the vault's key and the settings it was opened with. If the vault has others now, the draft is sealed anew as soon as the new key is there (`a_draft_follows_the_vault_to_a_new_master_password`, `drafts_that_wait_get_harder_to_open_with_the_vault`). If a lock comes before that, the draft goes, and a notice says so: what the former master password still opens must not stay (`a_lock_before_that_lets_the_draft_go`). So it does if it cannot be sealed anew (`a_draft_that_cannot_be_sealed_anew_is_let_go`). The same is true if the vault gets its new master password behind the lock, by a save that had begun before it.

It does not help against somebody who reads the memory of FerrisPass while the vault is unlocked. And there are two cases in which it does not help behind the lock either:

- A vault whose own changes are not in its file yet stays decrypted in memory with its key. With that key the draft can be read too.
- A background task may still be writing or reading the small file when the lock comes. Nothing can stop a key derivation in the middle, so the key of the vault and the random key are both in memory until it is done, for up to as long as one takes. An unlock leaves the key of the vault there in the same way.

The KeePass library does not wipe each of its buffers, so traces of the random key can stay in memory that was freed. The same is true of the text fields: they are emptied at a lock and not overwritten, as before.

## What it promises

- **No lock asks and none waits.** Command-L, the lock button, the menu, closing the window, the clock, sleep and the Mac's lock screen all do the same (`every_lock_keeps_what_was_typed`). The question "Save first?" stays where something really goes: "Cancel", another entry, another vault, Quit and the restart for an update.
- **The editor is as it was.** The same entry with all changes, the kind, empty fields that were added, files, what was rolled, a date nobody can read and half a letter that an input method had not finished. The cursor is in the first field with a change, unless somebody is typing a search. Hidden values are hidden again. A random test does 40 rounds of it through the window and 300 without.
- **What the entry was when the editor opened comes back too.** So the questions about a change elsewhere and about an entry that was deleted there are the ones the editor always asks.
- **It belongs to one vault.** Another vault can be unlocked and used meanwhile. Quick Access goes on to one as well while the entry waits, and stays with its vault once it is in the editor (`quick_access_goes_past_an_entry_that_waits`). If another entry is being edited when its own vault comes back, or a dialog is open, it waits until that is done, and so it does while nobody is in the main window. Of two that wait for one vault the newer one comes first. A vault is told by its first folder, which stays the same through saves, merges and new master passwords. Another vault in the same place does not get the entry, even if it has the same master password. A copy of the same vault, such as a backup that was put back, has the same first folder. It counts as the same vault and gets the entry.
- **It goes with a vault that waits for its save.** Both are behind the lock then, and one key brings back both. A lock while the save runs keeps the entry once, with the last text (`a_lock_during_a_save_keeps_it_once`). "Discard changes" there is about the vault and leaves the entry, which comes back to the vault as its file has it (`discarding_behind_the_lock_is_about_the_vault`). If the file has another master password by then or is another vault, the entry does not come back. Where a save has seen that, the screen says to [save it first](closing-and-copies.md#an-encrypted-copy), and the question before the discard names it. Where no save could open the file, as with a disk that is gone, nobody knows, and nothing is said.
- **The vault can be taken off the list.** The question before that says first that the unsaved changes are lost, and they go once the vault does. If the vault stays because something could not be deleted, so do they.
- **The lock screen says that something waits**, not what. If the vault itself has changes that are not in its file, it speaks of those, because somebody has to do something about them. Ferris sleeps beside an entry that waits, because nothing is lost. He goes when somebody is told that it is lost, or that quitting would lose it.

## What is lost

- What was typed before the random key was locked away. That takes as long as unlocking the vault, about a second after the editor opened. A notice says so.
- What is locked in the moment after the master password or the settings of the vault changed, before there is a key for that. A notice says so.
- A draft whose vault has got another master password or key file elsewhere while it was locked, or has been replaced by another vault. A notice says so once. If what is there now opens with another password or key file, it says only that, because nobody can tell then whether it is another vault (`another_vault_with_another_password_does_not_get_it`). If FerrisPass locks again before the small file was tried with the new key, nobody knows yet: the draft stays as it was until the next unlock.
- A draft whose vault is taken off the list.
- Everything when FerrisPass ends. Quit and the restart for an update warn once, with the number of entries, until something else waits. Quit in the Dock, logging out and shutting down ask nobody, as before.

The rule that the clock waits while the Mac is in use and an entry is not saved stays as it is. It is there so that somebody can look something up while they fill in an entry, and a lock in the middle of that is a nuisance even if nothing is lost.

## What it costs

The lock seals on the thread of the window. In a release build on an M3 Pro, with other builds running, the median of five:

| In the entry | Sealed in | Back in |
|---|---|---|
| no files | under 0.01 ms | under 0.01 ms |
| one file of 10 MB, the most that can be added at once | 11 ms | 12 ms |
| 100 MB | 122 ms | 128 ms |
| 250 MB, the most a vault's file can have | 0.36 s | 0.34 s |
| 1 GB, the most an entry can have to be edited | 1.4 s | 1.5 s |

`a_large_draft_is_sealed` measures it. The first entry that is opened after an unlock costs one key derivation more, in the background: the time and for that long the memory that unlocking the vault takes.

## To try on a Mac

- Type into an entry, wait for the auto-lock, unlock with Touch ID, with the password and with the Mac password.
- The same with the lid, with the Mac's lock screen and with Command-W.
- The first Command-E after an unlock: typing stays smooth while the key is made, also in a vault with an expensive key derivation.
- Quit with Command-Q while an entry waits, and shut down the Mac while one waits.
- VoiceOver on the lock screen reads the sentence about the entry that waits.
