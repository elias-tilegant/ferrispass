# One sign-in for each account

FerrisPass keeps the sign-in to Microsoft in the login keychain. Up to 0.9.6 it lay there under the mail address of the account. A private and a work account can have the same address, and then the second sign-in overwrote the first. macOS also tells `Anna@` and `anna@` apart, while FerrisPass did not when it counted who still needs a sign-in.

Now it lies under the id that Microsoft gives the account. The code is in `src/sync/sign_in.rs`.

## Which entry a vault uses

The settings of a synced vault have the id in `account_id`. It is `id` from `/me`, which needs no new permission. Somebody who was invited to an organization has another id there than at home, and counts as an account of its own.

| The settings | What happens |
|---|---|
| have no id, because 0.9.6 or an earlier version wrote them | The entry under the address is used, as before. Then FerrisPass asks Microsoft whose it is and whether that account opens the file. Only then the id is noted and the entry under it is made. Without an answer nothing changes, and the next unlock asks again |
| have an id | The entry under it is used. If it is gone or has run out, the one under the address is tried, because somebody can have signed in again with 0.9.6. It counts only if Microsoft names the same account |
| have no organization any more | 0.9.6 drops it when it writes the settings. If the account does not open the file, FerrisPass takes the organization from the address of the file and tries there |

Only the app finds out the id. macOS lets the program that made an entry read it and asks before another one may, so `ferrispass-cli` makes none and uses the one under the address until the app has unlocked the vault once.

The settings are a file that anybody can change. Something that cannot be an id is read as none: it has to be 1 to 64 letters, digits or hyphens.

## The entry under the address

1.0 still writes it, so that 0.9.6 on the same Mac goes on working after somebody has tried the new version. The version after 1.0 stops. Reading it stays longer than writing it, for whoever goes from 0.9.6 straight to a later version.

It belongs to one account at a time. A new sign-in takes its place only if no other vault leads to it, if it has run out, or if it is for the same account. Microsoft is asked before the lock over the sync state is taken, so the text of the entry is compared again with the lock. If another FerrisPass has written there meanwhile, it stays.

## What goes, and when

An entry goes as soon as no settings lead to it.

- **Disconnecting** deletes the sign-in first and then the settings, all in one hold of the lock. If macOS keeps the sign-in, the settings are still there: the vault stays connected, a notice says so, and the button works again. `keyring` reports a refused deletion as one that worked, so FerrisPass looks again afterwards. That reads no secret, and macOS has no reason to ask.
- **Taking a vault off the list** does the same. The vault stays in the list and connected.
- **Joining the same place with another account** writes the new settings and the new sign-in and deletes the old one. If one of these fails, all of it is as it was.
- **Signing in again** takes only the account it was. With an id the address may have changed. Without one the address has to be the same, and the file has to answer.

If two accounts share an address and one of them goes, the entry under the address gets the sign-in of the other.

## What stays behind

- "Disconnect" in 0.9.6 does not know the entry under the id and leaves it. Nobody searches the keychain for such entries. The same happens if 0.9.6 has written the settings and the vault is disconnected before the new version has unlocked it once.
- Whoever has two accounts with one address has already lost one of the two sign-ins. The vault it was for does not find its file, as in 0.9.6, and has to be disconnected and connected once more.
- The entry under the id is a new one for `ferrispass-cli`, so macOS asks once whether it may read it. It asked the same about the one under the address.
- macOS can ask for permission while the lock is held. Another FerrisPass then waits and says that it is busy, as before.

## To check on a Mac

1. Update from 0.9.6 with a synced vault: it syncs without a new sign-in, and macOS asks nothing about the keychain. In Keychain Access there are two entries of `ferrispass-sync`, one under the address and one under the id. Then `ferrispass-cli sync` on that vault: macOS asks once, and after "Always Allow" never again, in the app neither.
2. Open 0.9.6 again and sync, then the new version again: both sync without a new sign-in.
3. The same with a vault that somebody was invited to. 0.9.6 cannot sync it. The new version has to afterwards, without a new sign-in.
