# The settings of a vault

What the page of a vault and the Touch ID rows in the new settings need from the code: the actions in the state, and view models that decide what the rows say. How they are drawn is in [settings-window.md](settings-window.md).

## A new master password

`AppState::change_master_password` checks the current password, asks the judge about the new one and starts a save. `password_change` says how it went.

- The new key goes into the file with an ordinary save: one writer per file, a temporary file that is opened again with the new key, then the rename. Unsaved edits go along.
- The document takes the new key only when the file has it. If the save fails, both keep the old one, and nothing repeats the change by itself. What was unsaved besides is tried again with the old key.
- If another program changed the file meanwhile, the new key goes in with the merge. If the merge has a question, the change waits for the answer. Closing the question, another vault in front or a lock ends it, and the vault keeps the old password, as its file does. The row then says to bring the vault to the front in the main window and to try again, because only there somebody can be asked. A file that cannot be merged with, such as one with another password, is not replaced, and the change fails there. If it has another password, the row says how to get in with that one.
- Touch ID follows in the same step. If the keychain refuses the new password, the item is deleted. If that is refused too, the answer is `KeepsTheOld`, and Touch ID counts as on so that it can be turned off. `touch_id_is_outdated` remembers this in the list of the vaults with Touch ID, also after a restart, until Touch ID is turned off or on again, or opens the vault.
- How it went stays until somebody has read it or the next change begins, also behind the lock. An unlock ends it only if there is nothing to add to the new password.
- A lock in the middle takes the typed password. The save goes on with the key, and Touch ID is off afterwards.
- The file notes the time of the change (`MasterKeyChanged`).
- The key file stays what it was. The unlock screen suggests the key file next to the vault, so a vault that lost its own would be refused there with the right password. That has to change first.

**Synced vaults.** The copy in the cloud has the old password until the next upload. If another device writes to it before that, the merge opens it with the former key, which stays in memory until the cloud has a file with the new one, the sync ends or a lock comes. Each key has a number. It is kept with the file that was written with the key, under the same lock, and what is sent takes it along. So neither an edit during the upload nor a sync during the change leaves the vault in doubt about which key the copy has. The first copy in iCloud Drive counts from the moment it is on its way. If it does not come about, the former key goes. A copy that opens with none of the vault's keys has a password of its own, and no page says then that it has the old one. The former key stays, because whoever put that copy there can put the one from before back. Another device then finds a copy it cannot open. Its sync asks (`SyncQuestion::OtherPassword`) instead of failing, and goes on once the password was changed there to the same one, or the vault was unlocked with the new one.

`judge` is a parameter with the signature of `judge_master_password` in the first start: the password, and the names somebody would try first. The state adds the name of the vault to them.

## The other actions

| Function | What it promises |
|---|---|
| `turn_on_touch_id` | checks the password against the unlocked vault and stores it. A vault that only a key file opens is refused, because there is nothing to keep for it. When no vault had Touch ID before, "With the Mac password as well" goes off, from the lock screen too |
| `forget_biometric` | deletes the item, or returns `false` and Touch ID stays on |
| `stored_for`, `remove_vault` | says what there is, also which notices of the page Security are hidden on this Mac; the keychain goes first, and if it fails nothing else happens. The sign-in to Microsoft, the sync settings, the notes of the page Security and the place in the list follow, also those of a connection that was being written when the vault was locked. If the settings or the notes stay, so does the vault, and a notice says so. A vault that is unlocked again meanwhile, or whose password is just being checked, stays too, with its notes but without its sync and its Touch ID, and the notice says what is off. Whoever has turned one of them on again by then keeps it. A vault with something unsaved is not removed |
| `sign_in_after_disconnect`, `disconnect_sync_for` | says whether the Microsoft sign-in goes or which vaults still need it, by the same rule that deletes it, and deletes it before the settings. If macOS keeps it, the vault stays connected. See [sign-ins.md](sign-ins.md) |
| `remove_vault`, `disconnect_sync_for` | are refused while another vault is being connected, because ending a sync ends every connection on its way. The answer asks to finish or cancel that first |
| `connect_icloud_existing`, `fetch_shared_vault` | bring a new vault. Its lock screen does not take the place of an entry that somebody began meanwhile: the vault is in the list then, and a notice says so |
| `sync_question`, `accept_cost`, `put_off_cost` | the question about the cost of unlocking, with the settings of both sides. The sync rests while it stands, also after "Do not accept" |
| `unlocked_vault` | everything the page asks about an unlocked vault, in front or behind another one |

Accepting a higher cost also gives the vault on this Mac the stronger settings. Before, the next upload would have undone them.

## The view models

They are in `src/ui/vm/settings/`. Each has `Facts::read`, which looks at files and the state, and functions that make rows of it. `read` is for the moment a page comes up and for every change of the state, and not for every frame.

- `vault.rs`: `Facts::page` has the rows, their sentences and buttons, each button an `Act` with the function it stands for. `Facts::disconnect`, `remove` and `cost` are the questions that unfold in a row, `set_often` and `not_removed` belong to the choice and to a refusal.
- `new_password.rs`: which field an error belongs to, and how the change went.
- `touch_id.rs`: one switch per vault, the sentences below them, and the Mac password.

A sentence that is not true is not there. `Facts` has only what is so: whether the file is there, where the copy is, what the sync is doing, what opens the vault and whether Touch ID still has the right password. Each sentence asks these facts and not the usual case. "Goes to SharePoint right away" needs a sync that works, "stays here and in SharePoint" both files, "Up to date" a sync from today with everything in it, and the notice about DuckDuckGo stands wherever "Get" does. Who else needs a new master password stands beside its fields (`new_password_elsewhere`) and not on the page. `no_page_says_what_is_not_so` goes through all combinations of the facts and holds the sentences and buttons against these rules. `SyncFailure` keeps apart what a person can do something about: offline, a copy that is gone, an account that does not get to the file or is not allowed to change it, a full storage, a copy that cannot be read, one that cannot be combined with the vault, and everything else. A pause that Microsoft asks for is apart as well, because nobody has to do anything about it. The reason comes from the answer of Microsoft and never from a guess: a 403 is about the permission only if every code in it is (`accessDenied`, `accessRestricted`). With any other code, or without one, it stays "everything else".

## When a sync did not work

- **A pause.** Microsoft can ask for fewer requests (429 or 503). The row says so without a warning sign. The first interval after the pause tries again, for the vault in front and for every other unlocked one. If FerrisPass never syncs by itself, the row says "Sync again later." and has the button. That the vault is saved on this Mac stands there only if the file is there and the last save worked.
- **A copy that cannot be read** is damaged or larger than FerrisPass reads. It is never replaced: an upload names the version it is meant for, and FerrisPass does not take note of a version it could not read. OneDrive and SharePoint usually have earlier versions of a file, so the row says to restore one. iCloud Drive offers none. If nobody can put the file right there, the way is a second copy, and the first one stays.
- **A copy that cannot be combined with the vault** opens with the password and is another vault, or changes something the merge refuses. Neither side is changed. For somebody who shares the vault, the way is to ask, otherwise to disconnect. Once the right file is there again, "Sync now" goes on, and the row says so.
- **A copy that is gone** can come back out of the trash. The binding finds it again: iCloud Drive by its bookmark, also when icloud.com puts a new file at the same place, and OneDrive and SharePoint by the id of the file. That a file from the recycle bin has the id it had is what the interface of Microsoft suggests, not what its documentation says. So the row has "Sync now", and names the other way in case the file stays gone. A new file with the same name in OneDrive has another id and needs that other way. One that lies in the Trash counts as gone. For macOS it is still a file in iCloud Drive, and the bookmark follows it there, so up to 0.9.6 a sync went on in the Trash until somebody emptied it. Now nothing there is read, written or deleted. If the file on this Mac is gone as well, there is nothing to sync, and the row only says that the copy is not there.
- **Everything else** has the error itself at the end, in quotation marks. It is in English and there for whoever helps. `ServiceError::to_quote` leaves out whatever names a person, an organization, a file or a folder. `NotSynced` takes it along only while the reason has no name, so it is gone with the next status and with a lock. No other window shows it.

In the sidebar, a press on the line of the sync opens these settings if the reason has a name, and they say what helps. If there is no network, or the reason has no name, it tries again.

Every vault counts as somebody's own. The name and color of a vault, and one that is shared, have no place in the model yet.

## An account that may only read

Somebody can share a vault for reading only. After an upload that was refused for the permission, FerrisPass goes on fetching: every interval asks whether the file has changed, and what others changed is merged in. What was changed here stays on this Mac, and the row says so. Whoever changes nothing never sends the file, so they never hear of the permission.

- The file goes up again only when somebody causes it: a save, "Sync now", a new sign-in, or the first sync after an unlock. Once the permission is there, that upload takes everything along.
- Whether there is something to send is held in one place, as for every other vault: `local_is_ahead_of_the_cloud` compares the file with the one that was sent last. `src/app/state/may_only_read.rs` only remembers that an upload was refused, until somebody causes the next one or the vault is locked.
- After a merge the question is whether the merged vault has anything the file there does not (`has_something_new_for`). If somebody puts an older copy there, this Mac can be the last one with the newer entries, and keeps them. This is the same for every account.
- Which folders are open is no change. It stays in the file, but sends nothing by itself.
- One known case says too much. Another program that keeps no earlier versions changes an entry, and the disk of this Mac is full when that comes in. The next try takes the version from before, which is still in the vault here, for something of this Mac. With an account that may write this costs one upload. With one that may only read, the row says that changes stay on this Mac, although nobody has made any.
- A look in the background that is refused is shown like a sync somebody asked for, and goes away with the next look that works. A file that is not there is shown at the second look in a row, because OneDrive says that for a moment while somebody replaces it.

## What the design has and this has not

- "Choose again" for a copy that is gone: there is no single step for it. The row says to disconnect and set up again if the file does not come back, and has the button for the first.
- "One change since then is on this Mac only": FerrisPass knows that the file is ahead and not by how many changes. The sentence has no number.
- "Up to date" counts from the start of the app. Before the first sync the row says "Not synced since you unlocked it". If the last one was not today, the row says when it was and has no green sign.
- `start_favicon_download` works on the vault in front, so its button brings it there first.

## To check on a Mac

1. Change the master password of a vault with Touch ID, lock, and unlock it with the finger.
2. The same with the lid closed: Touch ID may be renewed or off, and the sentence has to fit.
3. Turn Touch ID on for the first vault: the Mac password is off. Close the lid: the lock screen says that the sensor is out of reach and offers the master password.
4. Turn Touch ID off and look in Keychain Access: the item is gone.
5. Remove a vault with SharePoint while a second one uses the same account: the sign-in stays. Remove the second one: it is gone.
6. Change the password on one Mac and sync a second one: it asks, and goes on after the same change there.
7. Raise the unlock time in KeePassXC on a synced copy: the question shows both settings, and after "Accept" both sides have the higher ones.
8. Delete a synced file in iCloud Drive: the row says that it is no longer there. While it lies in the Trash, change an entry here: the date of the file in the Trash stays. Put it back and choose "Sync now": the vault is up to date again, and the change is in the file. The same with a file that is deleted for good and copied to its place again, and with OneDrive and its recycle bin.
9. The folder of the file is named as in Finder, for `Documents` on a German Mac and for a folder in iCloud Drive.
10. Sync a vault with an account that may only read its file: the row says that the account isn’t allowed to change it. Microsoft documents the codes of its errors, but not which one an upload gets.
11. The same with a full OneDrive, and with a full site in SharePoint: the row says that it is full.
12. Save a vault in iCloud Drive while the storage of the account is full: some time later the row says that there is no space left. With more space it goes back to normal by itself. The page opens as fast as with any other vault.
13. The same account as in 10, with a second Mac that may write: a change there arrives here at the next interval, and one made here stays. Then allow the account to edit the file and choose "Sync now": the change arrives there.
14. Take the account the access to the file and wait one interval: the row says that it cannot get to the file. Give it back: the row is up to date again after the next one.
15. Open a vault from the folder of Dropbox, of Google Drive and of the OneDrive app: the row names the program and offers no sync.
16. Replace the copy in OneDrive with a file that is no vault: the row says that FerrisPass cannot read it. Restore the version from before there and choose "Sync now": the row is up to date again.
17. The same in iCloud Drive: disconnect, set the sync up again, and take the second copy. The first one is still there.
18. Replace the copy with another vault that has the same password: the row says that the two cannot be combined, and neither file has changed.
