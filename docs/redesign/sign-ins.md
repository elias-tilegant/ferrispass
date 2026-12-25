# One sign-in for each account

FerrisPass keeps the sign-in to Microsoft in the login keychain. Up to 0.9.6 it lay there under the mail address of the account. A private and a work account can have the same address, and then the second sign-in overwrote the first. macOS also tells `Anna@` and `anna@` apart, while FerrisPass did not when it counted who still needs a sign-in.

Now it lies under the id that Microsoft gives the account. The code is in `src/sync/sign_in.rs`.

## Which entry a vault uses

The settings of a synced vault have the id in `account_id`. It is `id` from `/me`, which needs no new permission. Somebody who was invited to an organization has another id there than at home, and counts as an account of its own.

| The settings | What happens |
|---|---|
| have no id, because 0.9.6 or an earlier version wrote them | The entry under the address is used, as before. Then FerrisPass asks Microsoft whose it is and whether that account opens the file. Only then the id is noted, and the sign-in that opened the file goes under it, also over an older one. Without an answer nothing changes, and the next unlock asks again. The same if something else lies under the address by then |
| have an id | The entry under it is used. If it is gone or has run out, the one under the address is tried, because somebody can have signed in again with 0.9.6. It counts only if Microsoft names the same account. If anything else is wrong with that entry, the vault needs a new sign-in, as without it. Only without a network, or while another FerrisPass is busy, nobody knows yet |
| have no organization any more | 0.9.6 drops it when it writes the settings. If the account does not open the file, FerrisPass takes the organization from the address of the file and tries there |

Only the app finds out the id. macOS lets the program that made an entry read it and asks before another one may, so `ferrispass-cli` makes none and uses the one under the address until the app has unlocked the vault once. After 0.9.6 has written the settings of a guest, the command line works again once the app has unlocked the vault.

Whoever syncs writes the settings back at the end, in the copy it began with. If the app has noted the id or the organization meanwhile, that stays.

The settings are a file that anybody can change. Something that cannot be an id is read as none: it has to be 1 to 64 letters, digits or hyphens.

## The entry under the address

A vault that has an id never writes it and only reads it. 0.9.6 on the same Mac goes on with the entry it has left there. Microsoft does [not revoke a refresh token](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens) when it is used to get new ones. For most accounts it lives for 90 days, for some guests only 12 or 24 hours, and 0.9.6 writes down a new one whenever it syncs. If it is not opened for that long, it needs a new sign-in.

So a vault that was connected or signed in again with 1.0 needs a new sign-in in 0.9.6.

A vault without an id still writes the entry, because it has no other one. The version after 1.0 stops that. Reading it stays longer than writing it, for whoever goes from 0.9.6 straight to a later version.

## Signing in again

One new sign-in is enough for all vaults of an account. The one it was started for and every other open one that waits for it, or whose last sync has failed, sync at once. A locked one finds the sign-in in the keychain when it is unlocked.

A vault whose settings have no id is left out, because another account can have the same address. It asks for a sign-in of its own.

It needs only the settings of the sync and nothing from inside the vault. So it also works for a vault that is behind another one or locked, and a lock does not end it: whoever is in the browser while the Mac locks does not have to begin again. The page then says that it is done. It ends when its window is closed, when the code has run out after a quarter of an hour, and when FerrisPass quits. Once somebody has signed in, closing the window comes too late, and the sign-in is stored and used. The steps are in `src/app/connect/again.rs`, and `src/app/services/sign_in_again.rs` asks Microsoft. The window for it comes later, and until then the old one signs in again.

Somebody who was invited to an organization has to sign in there and not at home. The settings name the organization. 0.9.6 drops it together with the id, so for settings without an id the address of the file names it. Settings with an id and no organization are of an account that gets to the file from home. A private OneDrive has none in its address, and there any account can sign in. If Microsoft does not know the name, the code is for any account as well, and the settings name no organization afterwards.

What was signed in for has to be what the vault has now. If it was disconnected meanwhile, or connected with another file, it is left alone.

A sync can have asked with the old sign-in just before the new one is there. So before it says that a sign-in has run out, it looks into the keychain again, up to three sign-ins for one sync. If the entry of 0.9.6 helps out after that, it takes the place only of the sign-in that was refused last. If the refusal arrives only after somebody has signed in, it is about the old sign-in, and the sync begins once more.

## What goes, and when

An entry goes with the last vault that needs it:

- The one under the id, unless another vault has that id.
- The one under the address, unless another vault has exactly this address and either no id or the same one. A vault with the id of another account has an entry of its own.

The page that asks before disconnecting goes by the same rule, so it says what will happen.

- **Disconnecting** deletes the sign-in first and then the settings, all in one hold of the lock. If macOS keeps the sign-in, the settings are still there: the vault stays connected, a notice says so, and the button works again. The entry under the address goes first, so it can be gone by then, and only 0.9.6 would miss it. `keyring` reports a refused deletion as one that worked, so FerrisPass looks again afterwards. That reads no secret, and macOS has no reason to ask. If the settings of any vault cannot be read, nothing is deleted, because nobody knows who needs the sign-in. The notice names the file. Damaged ones name no account and go alone.
- **Taking a vault off the list** does the same. The vault stays in the list and connected.
- **Joining the same place with another account** writes the new settings and the new sign-in and deletes the old one. If one of these fails, all of it is as it was.
- **Signing in again** takes only the account it was. With an id the address may have changed. Without one the address has to be the same, and the file has to answer. If the settings name another account by the time it is written, nothing is.

Connecting and signing in again ask for the settings of the other vaults only if a sign-in is left behind. So a file that cannot be read does not keep a new vault from being connected.

## What stays behind

- "Disconnect" in 0.9.6 does not know the entry under the id and leaves it. Nobody searches the keychain for such entries. The same happens if 0.9.6 has written the settings and the vault is disconnected before the new version has unlocked it once.
- If a sign-in has run out before the update and several vaults use it, each of them needs a new one, once. Before that nobody knows that they have the same account.
- Whoever has two accounts with one address has already lost one of the two sign-ins. The vault it was for does not find its file, as in 0.9.6, and has to be disconnected and connected once more.
- The entry under the id is a new one for `ferrispass-cli`, so macOS asks once whether it may read it. It asked the same about the one under the address.
- macOS can ask for permission while the lock is held. Another FerrisPass then waits and says that it is busy, as before.

## To check on a Mac

1. Update from 0.9.6 with a synced vault: it syncs without a new sign-in, and macOS asks nothing about the keychain. In Keychain Access there are two entries of `ferrispass-sync`, one under the address and one under the id. Then `ferrispass-cli sync` on that vault: macOS asks once, and after "Always Allow" never again, in the app neither.
2. Open 0.9.6 again and sync, then the new version again: both sync without a new sign-in.
3. The same with a vault that somebody was invited to. 0.9.6 cannot sync it. The new version has to afterwards, without a new sign-in.
4. Connect a vault with the new version and open it with 0.9.6: it asks for a new sign-in. After that both sync.
