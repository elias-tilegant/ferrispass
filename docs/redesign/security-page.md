# The page "Security"

FerrisPass can say which entries of the open vaults need care: expired, expires within 14 days, one password for several logins, easy to guess. For a vault other people read as well it can say which passwords somebody still knows who has left.

Both are pages of the [main window](p2-07d-main-window.md): a list in the middle, and on the right what to begin with, or the entry with what to do about it.

| Where | What |
|---|---|
| `src/app/health/` | the rules, as functions over entries that are lent to them |
| `src/keepass/document/health.rs` | what they read of a vault, and the one field they write |
| `src/app/state/health.rs` | all open vaults together, the estimates in the background, hiding a notice, the last day |
| `src/ui/vm/security/` | the page in words: list, overview, notice above an entry |
| `src/ui/vm/after_leave.rs` | the page "When someone leaves" in words |
| `src/ui/vm/main/apart.rs` | both as places of the window: their lists, the selection, the way to an entry of another vault and back |
| `src/ui/windows/main/security.rs` | what stands on the right, and what a press there does |
| `src/ui/ds/components/security/` | [the parts](p2-10-security-parts.md) it is drawn with |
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

`AppState::check_passwords` starts them; the window calls it when a vault is opened and after each change, because the sidebar has the number wherever somebody is. It looks at the entries only when a vault has changed. Sixteen passwords at a time go to a background thread. A result is kept with the time of the entry's last change, so an edit costs one estimate. Until that is there the last result counts, unless somebody has given the entry a new password here: a new title does not take an entry out of the list. Hiding a notice costs no estimate. Only the first 100 characters are looked at. A password made to be slow took 1.7 seconds in a debug build, off the main thread.

The results are a part of the vault's document in memory. When a vault is closed, alone or by a lock, they are gone with it. A lock also ends the run after the password it is at. The copies of passwords from a closed vault are overwritten without being estimated, and a result that comes in late is dropped.

## Hiding a notice

`AppState::hide_notice` hides an entry with all its reasons. In a vault of one's own it writes `QualityCheck`, a field of KDBX 4.1 that KeePass has for this. FerrisPass writes it into a 4.0 file too and leaves the version of the file as it is. The password still counts for the other entries that share it.

For a shared vault the choice stays on this Mac, in `security/<hash>.json` next to the sync settings, by the id of the entry. A mark in the vault hides nothing there. Whoever set it did not decide for the others, or set it before the vault was shared. When a private vault turns out to be shared, this Mac takes over the marks that are in it, once. So nothing its owner has hidden comes back for them. Not every mark is the owner's, though: one that somebody else has set comes in with a merge, which can be over before Microsoft is asked. So a mark in a private vault counts only once Microsoft has been asked after it came in and has said that nobody else gets to the file. Until then its notice is shown. Which marks count is kept in the same file, so that nothing changes for them after an unlock. A mark that has gone, also with an earlier version or with its entry, does not count any more once the vault is saved.

**Shared** means that the vault comes from OneDrive or SharePoint, unless Microsoft says that nobody else gets to the file. FerrisPass asks for that once after each unlock and each new connection, with the first sync that works, and again after one that has brought a new mark into a private vault. The file has to lie in the OneDrive of the account itself, and the list of its permissions may name nobody but that account. Whatever FerrisPass does not know in that list counts as somebody else, also a field beside the name of the owner. An account that is told it has no OneDrive, or may not ask for it, has its answer: the file is in the drive of somebody else. The look at every interval asks for `shared` along with the version of the file, so a file that is shared later counts as shared at the next interval. The code is in `sync/graph/who_else.rs` and `app/state/only_mine.rs`.

The last answer is kept in the sync settings, as `only_mine`. With it a private vault does not look like a shared one after an unlock until the new answer comes. A hidden notice goes into the vault only after an answer since the unlock. Before that it stays on this Mac.

One gap is left. Somebody can share a folder above the file while the vault is open. Microsoft does not write whether the file shows that. If it does not, FerrisPass learns it with the first mark somebody sets there, or after the next unlock.

A folder in iCloud Drive or on a network disk can be shared too, and FerrisPass does not hear of it. When the sync settings cannot be read, the vault counts as shared.

## What the page may say

- "Nothing to do right now" needs every password of every open vault checked, every vault in its file, nothing hidden and no known vault locked. With something hidden or locked, or after a save that failed, it is "Nothing else to do", and the overview names each vault that was not saved.
- After a vault is opened, the head says "Still checking…" and the overview gives no number of checked entries. The group "Easy to guess" gets the entries of a vault when all its passwords have been estimated once. An entry that is checked again later does not take the group away.
- "No password used twice" and its neighbors stand only when that is so for hidden entries as well, and only when every vault is in its file.
- The check mark and "New password saved" stand only when the file has the password and its estimate is there. Before that the row says "saving…" or "checking…". After a save that failed it says "not saved", and the notice says what the status bar says and offers no way on. Once the file has had the password, a later save of something else does not take the mark away.
- That mark belongs to the password that was saved here. It goes when the entry has no password any more, or gets another one, by a sync for example. A new title or note leaves it alone.
- "Continue with …" stands only when the entry is done. While its password is being saved or checked, nothing leads away from it.
- "Password expired" is the usual wording. When the password is known to be younger than the date, saved on this visit or later by its earlier versions, the notice and the overview speak of the date in the entry instead. The time in the entry counts, so a password changed later on the same day is younger.
- "The old one is under Earlier versions" stands only when the vault keeps them.

Two entries with one title say their folder, in their rows and in every sentence that names them: "Continue with Portal in Nordhafen AG". When the folder is the same as well, the sentence adds the vault. Two vaults with one name say their folder on the disk, as in the sidebar.

The list does not jump during a visit. Rows keep their order, an entry with a new password stays in its place, also among the hidden ones, and leaving the page ends that. A visit begins when somebody comes from another place. The way back from "When someone leaves", from an entry or from a search belongs to the same one. The heading of the hidden ones counts those that still are hidden; when only changed ones are left, it says "Changed". An entry whose new password is weak, or whose date has still passed, stays a normal entry of the list: changing a password does not change its date. When only the date is left, its notice has no steps and only asks for that.

## When someone leaves

`leaving::judge` compares each password with everything the vault had until the end of the last day, in all entries, their earlier versions and the Trash. An entry is

- **old** when its password was there by then, in any entry,
- **new** when it was not and the vault shows that it came later: the entry had another password before, or did not exist,
- **unknown** when the vault does not reach back that far.

The times decide, not the order of the versions, which differs between programs. A version without a time never makes an entry new.

In a vault that keeps no earlier versions no entry is new. A changed entry has nothing there that shows what changed, so it is unknown. The step for the entries then has no bar and no check mark, and says why.

While the last changes are not in the file, nothing on this page is done: no check mark, no "All new", neither for the entries nor for the password of the vault. Where one of them would stand, the page says "Still saving…", or "Not saved" and why, in the words of "Security". Whoever has left can still open the file as it is. Entries that are left to change stay as they are, with their count and the bar. A save that failed stands under the name of the vault as soon as one password is new.

The page is about one vault. With several shared ones the list of "Security" ends with one row for each, with its name.

The last day stays on this Mac, in the same file as the hidden notices. In the vault it would tell everybody that somebody leaves. No name is asked for.

The password of the vault gets a check mark when `MasterKeyChanged` is after that day. Taking away access and the earlier versions in SharePoint or OneDrive never get one, because FerrisPass cannot see them. Both steps name the place the file is in.

## In the window

The row "Security" stands at the foot of the sidebar, with the number of entries that need care and without one when there is none. Where the word after the number has no room beside the name, the number stands alone. The list, the arrow keys, the search and the page of an entry are those of every other place. What is different:

**An entry has a notice.** It stands above the fields, in the place of the main button: what is wrong, what to do in three steps, and one button. The steps are in the order that locks nobody out, the one the form names under a new password: roll and copy it here, change it there, save it here. "Change password" opens the form of the entry with the cursor in the password, and "Enter the new details" in the date. After a new password is in the file the entry stays in its place with a check mark, and the button leads to the next one.

**Return never signs in here,** whatever the entry is. It presses the button of the notice, or "Start here" on the overview. "Sign in" is a button of the second step and has no key. In production it asks as everywhere, under the notice, and the answer is a click there or a second one on "Sign in".

**The list goes through all open vaults, and the window shows one.** To choose an entry of another vault, with the mouse or the arrows, shows that vault, and the page is there again with the entry. The labels in the list do not change with it: a row names its vault when that is not the one most rows are from. Choosing a vault in the sidebar or in the vault switcher is no visit to this page and ends it. A right click on an entry of another vault shows it, and the menu opens with the next one: its commands are about the vault that is shown.

**No entry is chosen by itself.** When the one that is selected goes away, hidden, deleted or taken by a sync, the overview comes back. A neighbor would have another notice, and a Return on its way would mean that one.

**Escape** goes from an entry to the overview, from "When someone leaves" to "Security" and from there to what was in the window before: the place with its search and the entry, as far down as the list was, and the keyboard where it was. If the entry is gone by then, the one next to it is selected. When a vault is locked and "When someone leaves" ends with it, the way is the same. It ends where the window shows another vault. A search goes through the vault as everywhere, and clearing it comes back to the page and its entry.

"Hide notice" is in both menus of the entry, the "…" of the page and the one of the right mouse button, and only where the entry has a notice. A hidden one has a check mark there, and the same command shows it again. "Sign in" stands in the menu without a key here. When someone leaves, an entry with an old or unknown password has the same two steps under the name of its group, and one with a new password is an ordinary page.

"Change…" at the step "Change the vault’s master password" opens the settings on the page of the vault, where the master password is changed. The step is done as soon as the file has the new one. The step "Take away access" has no button yet: FerrisPass does not know the address of the file in the browser. "Type in" beside "Sign in" waits for typing from a button.

## What is built when

Both pages are built when something they say can have changed, never for a frame. The check of the passwords ends with one change of the state. "Security" is built again then, and "When someone leaves" is not, because it says nothing about how good a password is. Whether a password is younger than its date takes a look through all the passwords of its vault. One look answers it for every entry whose password is older, until something in a vault changes. The rows of the vault on screen come from its index. For rows of other vaults their entries are read once for the whole list.

`Debug` of both pages, and of the day somebody chose, prints which entry something is about by its id, and no text: the pages name logins, users and vaults, say who shares a password with whom, and when somebody was there last.

## Limits

- The step about the password of the vault is seen as done once the file on this Mac says that its password is new, no matter which program changed it. The copy in the cloud can still have the old one then, until the next sync. The page of the vault in the settings says so ([vault-settings.md](vault-settings.md)), this page doesn't.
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
| A mark in a shared vault hides nothing | `what_was_hidden_in_a_private_vault_is_shown_in_a_shared_one`, `what_others_hid_in_a_shared_vault_is_shown_here` |
| Only the owner alone in the list makes a vault private | `only_the_owner_alone_is_nobody_else` |
| A mark of somebody else is not taken over when a vault turns out to be shared | `only_the_marks_of_the_owner_are_taken_over` |
| A mark that has gone and comes back is nobody's | `a_mark_that_comes_back_through_the_file_is_nobodys`, `a_mark_that_was_gone_before_the_vault_was_closed_is_nobodys` |
| An account without a OneDrive is not asked at every interval | `an_account_without_a_onedrive_has_its_answer` |
| Without an answer since the unlock nothing goes into the vault | `without_an_answer_nothing_is_decided_for_others` |
| Sync settings that cannot be read mean shared | `the_settings_on_disk_say_whether_a_vault_is_shared` |
| Nothing is called done while an estimate is missing | `while_it_is_checking_nothing_is_called_done` |
| Nothing is called done while a vault is not in its file | `nothing_is_called_done_while_a_vault_is_not_in_its_file` |
| A password that is being written is not called saved | `while_the_file_is_written_it_says_so` |
| An entry without a user does not join two users | `two_users_are_never_one_login` |
| A vault that is closed alone takes its estimates and copies with it | `a_vault_that_is_closed_alone_takes_everything_with_it` |
| Without earlier versions nothing is new | `how_an_entry_stands_after_somebody_left` |
| A password known by the last day makes every entry with it old | `a_known_password_does_not_get_new_in_another_entry` |
| A version without a time makes no entry new | `how_an_entry_stands_after_somebody_left` |
| Nothing is done on "When someone leaves" before it is in the file | `nothing_is_done_before_it_is_in_the_file`, `a_failed_save_hides_nothing_that_is_left` |
| A password that is taken away or replaced loses its check mark | `a_password_that_was_taken_away_is_not_called_saved`, `a_password_from_elsewhere_ends_the_check_mark` |
| A password younger than the date is not called expired | `the_overview_does_not_call_a_new_password_expired`, `a_password_younger_than_the_date_did_not_expire` |
| The last day goes with its row | `the_last_day_goes_with_its_page`, `nothing_is_kept_of_a_locked_vault` |
| From another place a visit begins | `from_another_place_a_visit_begins` |
| No name, user, path or day in a log | `a_log_does_not_say_what_the_page_knows`, `a_log_does_not_say_who_has_left` |

## How to check this on a Mac

These need copies of vaults.

1. Hide a notice in a vault of your own, save, and open the file in KeePassXC: the entry is excluded from its reports. Exclude another one there: FerrisPass counts it as hidden.
2. With 2,000 entries, open the page and scroll the list while it still says "Still checking…". Nothing stalls. Lock during it: the lock is as quick as always.
3. Open two vaults with one password in both. Both entries are in the list, the one from the vault behind with its vault's name.
4. In a vault from SharePoint, hide a notice and choose a last day. Nothing is uploaded, and another Mac shows neither.
5. Set the region to Germany and to the United States: the last day reads "30. November 2026" and "November 30, 2026".
6. With two vaults open, go through the list with the arrow keys into the other vault and back. The list stays where it is and nothing flickers.
7. With VoiceOver, go through the list and an entry with a notice: a row says its reason, a step its number and its buttons, and after a new password "New password saved" is read out.
8. Leave the page open over midnight, or until an entry expires: the list and the number in the sidebar follow by themselves.
9. Once with a private Microsoft account and once with one of an organization, put a vault into your own OneDrive and sync it. "When someone leaves" is not there, and a notice hidden here is hidden on your other Mac as well. Then share the file with somebody: after the next interval "When someone leaves" is there.
10. The same, but share a folder above the file. If "When someone leaves" only comes after the next unlock, Microsoft does not show it at the file. Do it with a private Microsoft account as well, and lock and unlock. If "When someone leaves" is not there even then, the list of a private OneDrive does not have the permissions of the folders above the file, and an empty list must not count as private.
