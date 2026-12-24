# The page "Security", without its drawing

FerrisPass can say which entries of the open vaults need care: expired, expires within 14 days, one password for several logins, easy to guess. For a vault other people read as well it can say which passwords somebody still knows who has left.

Nothing of it is on the screen yet. The rules, the texts and the view models are there, and a window has to ask for them.

| Where | What |
|---|---|
| `src/app/health/` | the rules, as functions over entries that are lent to them |
| `src/keepass/document/health.rs` | what they read of a vault, and the one field they write |
| `src/app/state/health.rs` | all open vaults together, the estimates in the background, hiding a notice, the last day |
| `src/ui/vm/security/` | the page in words: list, overview, notice above an entry |
| `src/ui/vm/after_leave.rs` | the page "When someone leaves" in words |
| `locales/security.yml`, `locales/after_leave.yml` | the texts |

## What counts

An entry stands in the list once, under its most urgent reason, and its notice names the others. The order is expired, expires soon, reused, easy to guess. Production systems come first among the expired. Entries with one password stand next to each other. Nothing in the Trash is checked.

**Reused.** The passwords are compared where they are, by reference, and the comparison is gone when the function returns. A reference to another entry's password (`{REF:...}`) is skipped. What counts is the number of logins, not of entries. Two entries are one login when they lead to the same place as the same user:

| The entry has | Its place |
|---|---|
| an SAP system | SID, client and host |
| the field `SSID` | the name of the network |
| an address | host and port, without a word in front that only names the door: `www`, `login`, `accounts` and some more |
| none of these | an entry with the same title and user, or its own copy in another vault |

So `accounts.example.com` and `example.com` are one login, and so are a copy in another folder and the same login in two vaults. `nas.example.com` and `router.example.com` are two, and so are two users of one website, also when a third entry names the website and no user. Where a vault does not say enough, the answer is two: a notice too many can be hidden, and a missing one is never noticed.

**Easy to guess** is the estimate the details of an entry already show, for weak and fair. It leaves out a bank card (the fields `CVV`, or `Number` with `PIN` or `Holder`) and a code of up to eight digits in an entry without an address, a user or a network. Nobody can make those longer. An entry without a password, such as a note or an SSH key, has nothing to estimate.

## The estimates

`AppState::check_passwords` starts them; the window calls it when the page is there and after each change. Sixteen passwords at a time go to a background thread. A result is kept with the time of the entry's last change, so an edit costs one estimate. Until that is there the last result counts, unless somebody has given the entry a new password here: a new title does not take an entry out of the list. Hiding a notice costs no estimate. Only the first 100 characters are looked at. A password made to be slow took 1.7 seconds in a debug build, off the main thread.

The results are a part of the vault's document in memory. When a vault is closed, alone or by a lock, they are gone with it. A lock also ends the run after the password it is at. The copies of passwords from a closed vault are overwritten without being estimated, and a result that comes in late is dropped.

## Hiding a notice

`AppState::hide_notice` hides an entry with all its reasons. In a vault of one's own it writes `QualityCheck`, a field of KDBX 4.1 that KeePass has for this. FerrisPass writes it into a 4.0 file too and leaves the version of the file as it is. The password still counts for the other entries that share it.

For a shared vault the choice stays on this Mac, in `security/<hash>.json` next to the sync settings, by the id of the entry. An entry somebody else has marked in the vault can be shown again here without changing it for them.

**Shared** means that the vault comes from SharePoint. A folder in iCloud Drive or on a network disk can be shared too, and FerrisPass does not hear of it. When the sync settings cannot be read, the vault counts as shared.

## What the page may say

- "Nothing to do right now" needs every password of every open vault checked, every vault in its file, nothing hidden and no known vault locked. With something hidden or locked, or after a save that failed, it is "Nothing else to do", and the overview names each vault that was not saved.
- After a vault is opened, the head says "Still checking …" and the overview gives no number of checked entries. The group "Easy to guess" gets the entries of a vault when all its passwords have been estimated once. An entry that is checked again later does not take the group away.
- "No password used twice" and its neighbors stand only when that is so for hidden entries as well, and only when every vault is in its file.
- The check mark and "New password saved" stand only when the file has the password and its estimate is there. Before that the row says "saving …" or "checking …". After a save that failed it says "not saved", and the notice says what the status bar says and offers no way on. Once the file has had the password, a later save of something else does not take the mark away.
- "The old one is under Earlier versions" stands only when the vault keeps them.

The list does not jump during a visit. Rows keep their order, an entry with a new password stays in its place, also among the hidden ones, and leaving the page ends that. An entry whose new password is weak, or whose date has still passed, stays a normal entry of the list: changing a password does not change its date. When only the date is left, its notice has no steps and only asks for that.

## When someone leaves

`leaving::judge` compares each password with everything the vault had until the end of the last day, in all entries, their earlier versions and the Trash. An entry is

- **old** when its password was there by then, in any entry,
- **new** when it was not and the vault shows that it came later: the entry had another password before, or did not exist,
- **unknown** when the vault does not reach back that far.

The times decide, not the order of the versions, which differs between programs. A version without a time never makes an entry new.

In a vault that keeps no earlier versions no entry is new. A changed entry has nothing there that shows what changed, so it is unknown. The step for the entries then has no bar and no check mark, and says why.

The last day stays on this Mac, in the same file as the hidden notices. In the vault it would tell everybody that somebody leaves. No name is asked for.

The password of the vault gets a check mark when `MasterKeyChanged` is after that day. Taking away access and the earlier versions in SharePoint never get one, because FerrisPass cannot see them.

## For the window

1. Keep one `SecurityPage`. Call `refresh` with every change of the state and at `good_until`, and draw `vm`. That is cheap: without a change it compares a few numbers, and after `select` it only builds what stands beside the list.
2. Call `AppState::check_passwords` when the page opens and after each change of the state while it is open. It looks at the entries only when a vault has changed.
3. After a save in the editor, call `password_saved` if `EditDone::new_password` is set, before the next `refresh`.
4. Call `leave` when another place opens.
5. `EntryInVault` names an entry together with its open vault, as `EntryKey` does in the model of the main window. Both hold the same session number, so joining them is one conversion.
6. For the other page, call `after_leave` with a vault from `AppState::shared_vaults`, and `AppState::set_last_day` for the calendar. `Abilities` says which of its two buttons work.
7. `RowState` says whether a row gets a check mark. `NotDone` and `Tone::Underway` get no symbol that looks like one.

## Limits

- The step about the password of the vault has no button yet. It is seen as done once the file says that its password is new, no matter which program changed it. The change itself is in the settings of the vault ([vault-settings.md](vault-settings.md)).
- The notes on this Mac go by the path of the vault. A vault that is moved starts without them. Whoever takes a vault off the list deletes them.
- A vault that kept no earlier versions for a while and keeps them now does not show the gap. A password that was replaced in that time is not among the known ones, so an entry that has it again counts as new.
- KeePassXC used to mark entries in a custom field, `KnownBad`. FerrisPass does not read that.
- `zxcvbn` frees copies of parts of a password without overwriting them.

## How it is tested

The scenes of the design are compared as text in both languages. A random test invents up to three open vaults and a visit of up to 13 steps. After every step it checks the page against its own simple picture of the vaults: no entry twice, none from the Trash, no password in any text, the hidden ones counted, nothing called done while something is unchecked, and no row out of its order.

Every rule was taken out once, and each time a test failed. Among them:

| Taken out | Test that fails |
|---|---|
| A copy of a login does not count as another place | `a_copy_of_a_login_does_not_count_as_a_place` |
| Entries in the Trash are not checked | `the_page_says_what_is_so`, the random test |
| A lock forgets the estimates, also while a save is still running | `a_lock_ends_the_run_and_forgets_every_estimate` |
| A shared vault is not written when a notice is hidden | `a_notice_is_hidden_in_the_vault_or_on_this_mac` |
| Sync settings that cannot be read mean shared | `the_settings_on_disk_say_whether_a_vault_is_shared` |
| Nothing is called done while an estimate is missing | `while_it_is_checking_nothing_is_called_done` |
| Nothing is called done while a vault is not in its file | `nothing_is_called_done_while_a_vault_is_not_in_its_file` |
| A password that is being written is not called saved | `while_the_file_is_written_it_says_so` |
| An entry without a user does not join two users | `two_users_are_never_one_login` |
| A vault that is closed alone takes its estimates and copies with it | `a_vault_that_is_closed_alone_takes_everything_with_it` |
| Without earlier versions nothing is new | `how_an_entry_stands_after_somebody_left` |
| A password known by the last day makes every entry with it old | `a_known_password_does_not_get_new_in_another_entry` |
| A version without a time makes no entry new | `how_an_entry_stands_after_somebody_left` |

## How to check this on a Mac

These need the drawn page and a test vault.

1. Hide a notice in a vault of your own, save, and open the file in KeePassXC: the entry is excluded from its reports. Exclude another one there: FerrisPass counts it as hidden.
2. With 2,000 entries, open the page and scroll the list while it still says "Still checking …". Nothing stalls. Lock during it: the lock is as quick as always.
3. Open two vaults with one password in both. Both entries are in the list, the one from the vault behind with its vault's name.
4. In a vault from SharePoint, hide a notice and choose a last day. Nothing is uploaded, and another Mac shows neither.
5. Set the region to Germany and to the United States: the last day reads "30. November 2026" and "November 30, 2026".
