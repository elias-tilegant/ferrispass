# Unlocking, locking and Quick Access

What FerrisPass promises about secrets is in the [security contract](../security-contract.md).

## Unlocking

A vault opens with a master password, a key file or both. FerrisPass looks for a key file next to the vault: for `Private.kdbx`, first `Private.keyx` and then `Private.key`. You can pick another one.

Deriving the key runs in the background, one derivation at a time, and cannot be stopped midway. If you lock or switch to another vault in the meantime, the result is thrown away. A file can ask for far more memory or time than usual. FerrisPass then shows the cost and waits for you to agree, and asks again if the file later wants more.

While you type the master password, other programs cannot read the keys. macOS calls this secure event input. It affects every app, so FerrisPass turns it off when the field loses the focus or another app comes to the front. If macOS refuses it, the screen says so and the field still works.

### Touch ID

With Touch ID on, the master password is in your login keychain. FerrisPass asks for your fingerprint and then reads the item. The keychain does not demand the fingerprint; [the security contract](../security-contract.md#touch-id-and-the-login-keychain) says what follows from that. If you allow it, you can use your Mac password instead, for example with the lid closed.

The unlock screen shows the prompt automatically when its window is in front. After a lock, or once you have used Quick Access or the menu bar icon, it waits until you press the button.

## Locking

FerrisPass locks when you press ⌘L or the lock button, choose "Lock everything" in a menu, or close the main window, which only hides it. You can turn off the lock on closing in the settings. FerrisPass also locks when the Mac or its display sleeps, the screen locks, the screen saver starts, somebody switches to another user, or you have not used it for a while.

All of these go through `lock_all`, which locks every open vault. It turns off secure event input, stops any typing in progress, closes Quick Access and forgets its search, closes the vaults, clears FerrisPass's own copy from the clipboard and deletes the files made to sign in to SAP GUI. The windows then clear their fields. macOS keeps a picture of windows you cannot see, for example for Mission Control, so FerrisPass redraws those too. The small picture of a window in the Dock does not change when the window is redrawn, so a lock puts a small lock screen there. It is the same for every vault.

If an entry has unsaved changes, no lock asks about them or waits. The draft is sealed and stays in memory, and the editor opens with it again after the unlock. When it can be lost is in the [security contract](../security-contract.md#an-entry-you-have-not-saved). An unlock is slow on purpose, and a lock must not be, so the slow part is done in advance: when an editor opens and the vault has no such key yet, FerrisPass makes a random key and wraps it in a small KDBX file in memory, with the vault's key and its key derivation (`src/keepass/draft_key.rs`). The lock only has to seal the draft and wipe the random key. Sealing with a key taken quickly from the master password would be simpler, but then a guess at the draft would be the cheap way to the master password of the whole vault. When the drafts are sealed, opened and dropped is in `src/app/state/drafts.rs`.

A vault with changes that are not saved yet is out of reach at once, but stays decrypted in memory until a save works or [you discard them](saving-and-syncing.md#when-a-save-fails).

When the Mac wakes, FerrisPass locks again in case it missed that the Mac went to sleep. macOS can report this when you are already back, so a vault you unlocked in the last five seconds stays open.

## The idle clock

By default FerrisPass locks after four minutes without input to FerrisPass. Input is a key, a click or a scroll in one of its windows, the pointer moving over the one in front, a global shortcut, a click on the menu bar icon, or an action by VoiceOver or Voice Control. Syncing does not count, and work in other apps only counts while the entry editor has unsaved changes. The lock then waits until the Mac has been idle for the same time as well, but no longer than an hour after the last input to FerrisPass (`lock_is_due_with` in `src/app/services/activity.rs`). Without that, somebody who spends five minutes in a browser collecting the details for an entry would have to unlock again in the middle of it.

You can have it count input to the whole Mac instead. That includes input made by programs, so a tool that moves the mouse keeps the vault open.

The check runs every five seconds and compares the time of day, because Rust's `Instant` stops while the Mac sleeps. An open menu holds it up, so a shortcut or a menu command first checks whether a lock is overdue. The click that closes the menu has already reset both idle times by then. So FerrisPass remembers the longest break that ended more than 15 seconds after the last check, and the next check counts it too (`activity::check`). A test in `tests/architecture.rs` lists the places that may report activity, and a new kind of input needs a line there.

## Quick Access

⌃⌥⌘P opens Quick Access over the app you are in. You can change it or turn it off.

It is a panel that takes the keyboard without making FerrisPass the active app. When it closes, the cursor is still in the text field of the app you came from, and you can paste. A hidden main window stays hidden. Only commands that need it switch to FerrisPass.

The panel closes on Escape once the search is empty or something has just been copied, on ⌘W, when you press the shortcut again, and when it loses the keyboard. The search text comes back if you open it again within two minutes.

### While the vault is locked

You can type your search before the vault is open. You might type your master password there by mistake, so the panel shows dots, uses secure event input, and drops the text after 30 seconds. If macOS refuses secure event input, the panel accepts no text and sends you to the main window. Return starts Touch ID; opening the panel does not. After the unlock, the text becomes the search, unless it looks like a password: several words that match nothing.

The panel shows nothing from the vault and never asks for the master password. Without Touch ID, it sends you to the main window.

### What it searches

Quick Access searches the vault that the main window shows. If nothing matches, it lists the other unlocked vaults, up to five, and Return goes on with the same search in the one you choose. The main window then shows that vault too. It looks at titles, addresses, user names, tags and folder names. It also finds a Wi-Fi network by its name and an SAP system by its system ID and client, unless these fields are protected. It does not look at passwords, notes, card numbers or other fields. Entries in the trash do not appear.

Every word you type has to match. One or two letters match only at the start, three match anywhere, and longer words may contain a typo.

### The order of the results

1. An entry whose full title, or whose SAP system ID and client, you typed
2. Favorites
3. Entries used since the vault was unlocked, most recent first
4. Everything else, by how well it matches

Only the last group is sorted by how well the text matches, so the order of the others stays familiar. The main window sorts its search the same way.

The panel lists nine entries at most. Before you type, it shows the favorites, then the entries you have used, then the rest by title.

### What Return does

Return signs in to an SAP system through SAP GUI, opens the website of a login, or copies the number of a card. Otherwise it copies the password, or shows the entry in FerrisPass if it has none. The bar at the bottom names the action. The panel stays open after a copy.

Results move while you type, so a fast Return could hit the wrong row. Anything that touches a secret needs its row in view for 300 milliseconds. If you press earlier, nothing happens and the bar tells you to press again. Before the first sign-in to a production SAP system after an unlock, the bar asks you to confirm by pressing the same key again. [The security contract](../security-contract.md#the-question-before-a-production-system) says when else it asks.

## The clipboard

FerrisPass marks what it copies out of an entry as confidential and keeps it out of Universal Clipboard. The mark is a convention, and clipboard managers may ignore it. If the copy cannot be written with its marks, FerrisPass copies nothing.

The copy is cleared after ten seconds by default, and always on lock and quit, even with "Never". A password you have to paste into SAP GUI yourself stays longer. FerrisPass uses the clipboard's change count to tell whether something newer is there, leaves that alone, and never reads the contents. After a crash, a copy can stay until you copy something else: the next start removes it only if macOS lets FerrisPass look at the clipboard without asking.

A copied one-time code is cleared when it expires, or earlier. If it has less than five seconds left, FerrisPass waits for the next code and copies that.

Text you select in an ordinary field and copy with ⌘C is a normal copy. It has no marks and is not cleared.

## Typing in

FerrisPass can type a login into another app, if you give it the Accessibility permission. ⌃⌥⌘V types into the app in front. This shortcut is off until you turn it on in the settings. To type the selected entry, press ⇧⌘T in the main window or choose the command in the entry's menu, and click where the login should go within three seconds.

With ⌃⌥⌘V, FerrisPass picks the entry by a window title stored in it, or by an app name that equals the host in its address. If several entries match, it types nothing. In browsers it picks none, because a web page chooses its own title. You set these window titles in KeePassXC or KeePass; FerrisPass cannot edit them.

Before each step FerrisPass checks that the same app is in front and that the keyboard has not moved to another one, and stops if it has. It cannot notice that you switched to another window or tab of that app. More limits are in [the security contract](../security-contract.md#typing-in-and-window-titles).

If the main window is not in front, a small display that never takes the keyboard says what happened.

## The menu bar icon

A click opens Quick Access, and a right-click opens a menu, for example to lock or to clear the clipboard. The icon is a shell, closed while everything is locked and open while a vault is unlocked. While something FerrisPass copied is on the clipboard, the shell is filled, and it empties as the time runs out. You can hide the icon in the settings.

## Where the code is

- Unlocking: `src/app/unlock/`, `src/ui/shell/unlock.rs`, `src/platform/secure_input.rs`
- Touch ID: `src/app/unlock/touch_id.rs`, `src/biometric/`
- Locking: `src/app/services/lock.rs`, `src/app/state/lock.rs`, `src/session_lock.rs`
- Idle clock: `src/app/services/activity.rs`, `src/platform/system_idle.rs`
- Quick Access: `src/ui/windows/panel/`, `src/ui/vm/panel.rs`, `src/platform/activation.rs`, `src/app/services/hotkeys.rs`
- Search and order: `src/app/search.rs`, `src/app/search/`
- What Return does: `src/app/registry/`
- Clipboard: `src/app/services/clipboard.rs`, `src/clipboard_macos.rs`
- Typing in: `src/autotype/`, `src/ui/shell/auto_type.rs`, `src/ui/windows/hud.rs`
- Menu bar icon: `src/app/services/menubar/`, `src/platform/status_item.rs`
