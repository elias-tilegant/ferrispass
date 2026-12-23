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

So `accounts.example.com` and `example.com` are one login, and so are a copy in another folder and the same login in two vaults. `nas.example.com` and `router.example.com` are two, and so are two users of one website. Where a vault does not say enough, the answer is two: a notice too many can be hidden, and a missing one is never noticed.

**Easy to guess** is the estimate the details of an entry already show, for weak and fair. It leaves out a bank card (the fields `CVV`, or `Number` with `PIN` or `Holder`) and a code of up to eight digits in an entry without an address, a user or a network. Nobody can make those longer. An entry without a password, such as a note or an SSH key, has nothing to estimate.

## The estimates

`AppState::check_passwords` starts them; the window calls it when the page is there and after each change. Sixteen passwords at a time go to a background thread. A result is kept in memory with the time of the entry's last change, so an edit costs one estimate. Only the first 100 characters are looked at. A password made to be slow took 1.7 seconds in a debug build, off the main thread.

A lock ends the run after the password it is at, forgets every result, and drops a result that comes in late.

## Hiding a notice

`AppState::hide_notice` hides an entry with all its reasons. In a vault of one's own it writes `QualityCheck`, a field of KDBX 4.1 that KeePass has for this. FerrisPass writes it into a 4.0 file too and leaves the version of the file as it is. The password still counts for the other entries that share it.

For a shared vault the choice stays on this Mac, in `security/<hash>.json` next to the sync settings, by the id of the entry. An entry somebody else has marked in the vault can be shown again here without changing it for them.

**Shared** means that the vault comes from SharePoint. A folder in iCloud Drive or on a network disk can be shared too, and FerrisPass does not hear of it. When the sync settings cannot be read, the vault counts as shared.

## What the page may say

- "Nothing to do right now" needs every password of every open vault checked, nothing hidden and no known vault locked. With something hidden or locked it is "Nothing else to do".
- While estimates are missing, the head says "Still checking ...", the group "Easy to guess" is not there, and no number of checked entries is given.
- "No password used twice" and its neighbors stand only when that is so for hidden entries as well.
- "New password saved" stands only when the file has it. While it is being written the notice says so, and after a failure it says what the status bar says.
- "The old one is under Earlier versions" stands only when the vault keeps them.

The list does not jump during a visit. Rows keep their order, an entry with a new password stays in its place with the time and a check mark, and leaving the page ends that. An entry whose new password is weak, or whose date has still passed, stays a normal entry of the list: changing a password does not change its date. Its notice then has no steps and only asks for the date.

## When someone leaves

`leaving::judge` compares each password with everything the vault had until the end of the last day, in all entries, their earlier versions and the Trash. An entry is

- **old** when its password was there by then, in any entry,
- **new** when it was not and the vault shows that it came later: the entry had another password before, or did not exist,
- **unknown** when the vault does not reach back that far.

The times decide, not the order of the versions, which differs between programs. A version without a time never makes an entry new.

The last day stays on this Mac, in the same file as the hidden notices. In the vault it would tell everybody that somebody leaves. No name is asked for.

The password of the vault gets a check mark when `MasterKeyChanged` is after that day. Taking away access and the earlier versions in SharePoint never get one, because FerrisPass cannot see them.

## For the window

1. Keep one `SecurityPage`. Call `refresh` with every change of the state and at `good_until`, and draw `vm`.
2. Call `AppState::check_passwords` when the page opens and after each change of the state while it is open.
3. After a save in the editor, call `password_saved` if `EditDone::new_password` is set, before the next `refresh`.
4. Call `leave` when another place opens.
5. `EntryInVault` names an entry together with its open vault, as `EntryKey` does in the model of the main window. Both hold the same session number, so joining them is one conversion.
6. For the other page, call `after_leave` with a vault from `AppState::shared_vaults`, and `AppState::set_last_day` for the calendar. `Abilities` says which of its two buttons work.

## Limits

- The app cannot change the password of a vault yet, so that step has no button and is only seen as done when another program did it.
- The notes on this Mac go by the path of the vault. A vault that is moved starts without them.
- With no earlier versions kept, entries stay unknown until their password is changed.
- KeePassXC used to mark entries in a custom field, `KnownBad`. FerrisPass does not read that.
- `zxcvbn` frees copies of parts of a password without overwriting them.

## How it is tested

The scenes of the design are compared as text in both languages. A random test invents up to three open vaults and a visit of up to 13 steps. After every step it checks the page against its own simple picture of the vaults: no entry twice, none from the Trash, no password in any text, the hidden ones counted, nothing called done while something is unchecked, and no row out of its order.

Each of 49 rules was taken out once, and each time a test failed. Among them:

| Taken out | Test that fails |
|---|---|
| A copy of a login does not count as another place | `a_copy_of_a_login_does_not_count_as_a_place` |
| Entries in the Trash are not checked | `the_page_says_what_is_so`, the random test |
| A lock forgets the estimates, also while a save is still running | `a_lock_ends_the_run_and_forgets_every_estimate` |
| A shared vault is not written when a notice is hidden | `a_notice_is_hidden_in_the_vault_or_on_this_mac` |
| Sync settings that cannot be read mean shared | `the_settings_on_disk_say_whether_a_vault_is_shared` |
| Nothing is called done while an estimate is missing | `while_it_is_checking_nothing_is_called_done` |
| A password that is being written is not called saved | `while_the_file_is_written_it_says_so` |
| A password known by the last day makes every entry with it old | `a_known_password_does_not_get_new_in_another_entry` |
| A version without a time makes no entry new | `how_an_entry_stands_after_somebody_left` |

## How to check this on a Mac

These need the drawn page and a test vault.

1. Hide a notice in a vault of your own, save, and open the file in KeePassXC: the entry is excluded from its reports. Exclude another one there: FerrisPass counts it as hidden.
2. With 2,000 entries, open the page and scroll the list while it still says "Still checking ...". Nothing stalls. Lock during it: the lock is as quick as always.
3. Open two vaults with one password in both. Both entries are in the list, the one from the vault behind with its vault's name.
4. In a vault from SharePoint, hide a notice and choose a last day. Nothing is uploaded, and another Mac shows neither.
5. Set the region to Germany and to the United States: the last day reads "30. November 2026" and "November 30, 2026".
