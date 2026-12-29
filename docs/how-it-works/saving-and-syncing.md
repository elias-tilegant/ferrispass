# Saving and syncing

A vault is one KDBX file, such as `Private.kdbx`. FerrisPass works with the file on your Mac. If you sync the vault, a second file is in [iCloud Drive](../getting-started-icloud.md) or in [OneDrive or SharePoint](../getting-started-sharepoint.md).

## Saving

FerrisPass saves every change automatically. It encrypts a copy of the open vault in the background, and whatever you change in the meantime goes into the next save.

1. FerrisPass locks the vault file and a second file next to it, `Private.kdbx.ferrispass.lock`. The second one keeps `ferrispass-cli` from writing at the same time, and stays in the folder.
2. It compares the SHA-256 of the vault file with the version it last read or wrote. If they differ, another program has changed the file.
3. It writes the new vault to a temporary file in the same folder, makes sure it is on the disk, and reads it back. If the master password is new, it also opens that file with it.
4. It compares the vault file once more and renames the temporary file over it.

If something fails before the rename, the vault file is unchanged. After a crash you have the old file or the new one, and a file ending in `.tmp` can be left behind. If a program ignores the locks and writes between the last comparison and the rename, its change is lost.

FerrisPass writes KDBX 4 only. It opens the older KDB and KDBX 3, but to change such a file you first have to convert it, for example in KeePassXC. It does not save a file that has a second name on the disk (a hard link), because that name would keep the old content.

The vault inside the file is XML, which has no way to write most control characters. Text copied from another program can contain some that nobody sees. FerrisPass turns those that end a line or a page into line breaks and leaves out the others, because KeePassXC refuses to open a vault that contains one. This does not affect protected fields such as the password, which are stored in another way.

### When a save fails

Your changes stay in the open vault. FerrisPass keeps trying, usually first after five seconds and then at longer intervals, up to five minutes. If the same save can never work, for example because the file now has another password, or if you have to choose between two versions first, it tries again only after your next change or when you ask.

If the file is gone, FerrisPass does not create it again by itself, because you may only have moved it. Put it back, and the next try saves to it. If it is gone for good and its folder is still there, choose "What to do" and then "Create it again". FerrisPass writes the open vault to a temporary file, opens that once with the vault's key, and gives it the old name only if no file has it by then. Touch ID and syncing go on as before. If FerrisPass is locked, unlock the vault first. That works without the file.

After a failed save, "What to do" offers "Save an encrypted copy…". Sometimes that is the only way out, because the vault's file has another password by now or another vault has taken its name. FerrisPass writes the whole open vault to a place you choose, and the copy opens with the master password and key file the vault has in FerrisPass at that moment. It is a copy and not a save, so the vault still counts as not saved. Lock, discard the changes (those of every vault that waits behind the lock go with them), unlock the vault again, and carry over from the copy what is missing.

A lock does not drop the changes. Nobody can open the vault without its password, but it stays in memory until a save works or you choose "Discard changes" on the lock screen. "Quit" waits for a save that is still running. After a failed one it warns you once, and if you quit again, the changes are lost. Quitting from the Dock, logging out and shutting down give no warning.

## When another program has changed the file

FerrisPass does not watch the file. An open vault shows the old content until the next save finds the change. That save reads the file with the vault's own key, merges it with the open vault, and writes the result only if the file is still the one it read. If the file keeps changing, the save fails after three attempts and is tried again later.

FerrisPass neither merges nor replaces a file if it has another password or key file, is damaged, is in an older format, is over the limits below, or costs more to unlock than you have allowed. It tells you the reason.

A sync fails until a save or an unlock has read the changed file.

## Merging two copies

The rules are the same for a changed file and for a copy in the cloud.

Every entry contains its earlier versions. FerrisPass looks for the latest one that both copies have, and compares both with it to see which side changed which field. What only one side changed stays, whatever the clocks say. If both changed the same field to different values:

- You are asked about a password, a key for one-time codes, a passkey and any field that is or was hidden. The only exception is an entry that ends up in the trash: you are not asked if its versions show which value was set later and keep the other one.
- For everything else, the copy in which the entry was changed last wins. You are asked if the two times are equal, if one is missing, or if one is more than ten minutes ahead of this Mac.
- Tags that either side added or removed are combined.

The value that loses stays in an earlier version of the entry, if the vault keeps any. Folders and the settings of the vault have no earlier versions. For them the later change wins or you are asked, and the other value is gone.

If one side deleted an entry for good and the other has changed or moved it since, FerrisPass does not delete it automatically. An entry that is in the trash stays there. For any other you are asked whether to keep it or move it to the trash. In a vault without a trash, the second answer deletes it for good.

Questions wait on the page "Differences", which you open from the sidebar, and nothing is merged before the last answer. A question about the file blocks saving, and one about the cloud blocks only the sync. If one side changes what you were shown, you are asked again. A lock drops the questions and the answers you have given so far, and the next comparison asks again.

FerrisPass leaves markers in the plugin data of the vault, its folders and its entries, which KeePassXC shows. Their names begin with `FerrisPass.Deleted`, `FerrisPass.Answer` or `FerrisPass.Stayed`. They tell your other Macs what was known when something was deleted, what you have answered, and which entry has stayed in the trash although it was deleted elsewhere. They never hold values.

[`ferrispass-cli sync now`](../cli.md#syncing) takes the later of two secrets without asking if both times are known, unless you pass `--ask-all`.

### What a wrong clock can do

Without a common version, FerrisPass can only go by the times. It still asks about a secret, unless the times say that only one side has changed since the last sync. If the clock of one Mac is wrong, an older value can win. The other value is normally among the earlier versions. A password can be lost if the vault keeps two versions or fewer. It can also be lost if two Macs change the same entry within one second, because KDBX times have whole seconds.

Keep at least the usual ten versions, and use the same version of FerrisPass on every Mac. FerrisPass 0.9 compares whole entries by their time and asks less.

## Earlier versions

When an entry changes, what it held before becomes an earlier version, attachments included. If you bring one back, the current state becomes an earlier version itself, and the folder and the star stay as they are. You cannot delete a single version.

How many versions an entry keeps is a setting in the vault, `HistoryMaxItems`, with ten as the default. FerrisPass follows it but cannot change it. Over the limit, exact duplicates are removed first and then the oldest versions. FerrisPass does not apply `HistoryMaxSize`, KeePass's limit for their size.

FerrisPass keeps no backup of the vault file, so make your own.

## Syncing

After each save FerrisPass uploads the encrypted file. Opening or closing a folder in the sidebar is saved too, but is uploaded only with the next real change. FerrisPass checks the cloud for changes when you unlock a synced vault, and every 15 minutes while it is unlocked. You can choose another interval. With "never" it does not check when you unlock either. ⌘R syncs at once.

Every upload names the version of the cloud copy that it replaces. If there is a newer one, FerrisPass downloads and merges it, saves the result on your Mac and then uploads that. Without a network, your changes are uploaded with a later sync.

The first upload never replaces a file. If the name is taken, FerrisPass checks that file and syncs with it only after you confirm. If you disconnect a vault later, both files stay.

### iCloud Drive

FerrisPass recognizes a version by the SHA-256 of its content, and still finds the file after you rename or move it. A file in the Trash counts as gone. macOS does the uploading, so FerrisPass cannot tell when the file has reached Apple. macOS only tells it when your iCloud storage is full, and the settings of the vault then say so.

### OneDrive and SharePoint

FerrisPass addresses the file by its id in Microsoft Graph, so you can rename it or move it within its library. It recognizes a version by its ETag, and Microsoft refuses an upload that names an old one. When your sign-in runs out, your changes stay on the Mac until you sign in again.

If Microsoft cannot be reached when you unlock the vault, for example because your Mac has just woken up and is not online yet, FerrisPass tries again by itself: first after 5 seconds, then after longer and longer pauses of up to 5 minutes. It does not if you have turned the check off, or if you have to do something first, such as sign in again. A save or ⌘R always tries at once.

### What holds up a sync

- The copy has another master password. The sync waits until both are the same.
- The copy costs more to unlock than you have allowed. If you accept, your vault gets the stronger settings too.
- The copy is damaged, too large or a different vault. FerrisPass says so and does not replace it.
- Your account may only read the file. You get changes by others, but yours stay on the Mac.

## Damaged and very large files

FerrisPass opens and saves files up to 250 MB. Deriving the key may take up to 1 GiB of memory. If it would take more than a few seconds with Argon2, you are asked first. The limits apply to saving too, so a saved vault can be opened again. A new attachment can be up to 10 MB, because every save writes it again.

A file FerrisPass cannot read stays as it is. Small faults, such as an impossible date, are corrected when the vault opens and saved with your next change. [The security contract](../security-contract.md#damaged-and-hostile-vault-files) lists them and has more limits.

## Where the code is

- Writing the file: `src/keepass/document.rs`, `src/app/state/save.rs`
- Failed saves: `src/app/state/failed_saves.rs`, `src/app/services/save_retry.rs`
- A changed file: `src/app/state/changed_file.rs`, `src/app/state/merge_save.rs`
- Merging: `src/keepass/merge.rs`, `src/keepass/merge/` (tests in `rules/` and `random.rs`)
- Questions: `src/app/state/differences.rs`
- Earlier versions: `src/keepass/history.rs`, `src/keepass/document/versions.rs`
- Syncing: `src/app/state/sync.rs`, `src/app/state/binding.rs`, `src/app/services/restore_retry.rs`, `src/sync/service.rs`, `src/sync/icloud.rs`, `src/sync/graph.rs`
- Limits and damaged files: `src/keepass/limits.rs`, `src/keepass/damaged_files.rs`
