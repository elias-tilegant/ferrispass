# Security contract

These are the exact promises FerrisPass makes about your passwords, together with their limits. [SECURITY.md](../SECURITY.md) has the short version and says how to report a problem.

The rules hold from version 1.0.0 on. A build that breaks one of them has a vulnerability. The sections [Cryptographic summary](#cryptographic-summary) and [Unsafe code](#unsafe-code) describe how FerrisPass is built. One rule there is a promise too: new `unsafe` code goes only into a module of its own under `src/platform/`, and it is added to the list.

- [The vault file](#the-vault-file)
- [The master password](#the-master-password)
- [Locking](#locking)
- [Touch ID and the login keychain](#touch-id-and-the-login-keychain)
- [Quick Access and the menu bar icon](#quick-access-and-the-menu-bar-icon)
- [The clipboard](#the-clipboard)
- [The main window](#the-main-window)
- [The entry editor](#the-entry-editor)
- [Typing in and window titles](#typing-in-and-window-titles)
- [Shortcuts and opening at login](#shortcuts-and-opening-at-login)
- [Signing in to SAP GUI](#signing-in-to-sap-gui)
- [Sync](#sync)
- [The Security page](#the-security-page)
- [Files of an entry](#files-of-an-entry)
- [Updates](#updates)
- [The command line](#the-command-line)
- [Damaged and hostile vault files](#damaged-and-hostile-vault-files)
- [Cryptographic summary](#cryptographic-summary)
- [Unsafe code](#unsafe-code)

## The vault file

### Saving

Right before a save replaces the file, FerrisPass compares it with what it last read or wrote. If another program has changed the file, the save reads it with the vault's own key, merges both sides and replaces exactly what it read. One gap is left: a program that ignores the locks on the file and writes between that comparison and the replacement loses its change.

FerrisPass neither merges with nor replaces a file that

- has another password or key file
- is damaged
- is in an older format
- is larger than 250 MB
- has [more in it than FerrisPass opens](#what-is-refused)
- costs more to unlock than you have allowed

What FerrisPass has read from the file leaves memory as soon as the save is over, unless you have to choose which version stays. That question, and one about the copy in the cloud, waits in the main window without covering anything. Until you have answered, the other copy stays open in memory. It is dropped once everything is answered and saved, once nothing is left to ask, when the vault is closed, or when FerrisPass locks. Your answers are dropped with it. While they wait, neither the other copy nor the answers are written to disk.

FerrisPass never creates a missing vault file again by itself, because you may only have moved it. If its folder is still there and can be written to, "What to do" offers "Create it again". FerrisPass then writes the open vault to a temporary file that only you can read, opens it once with the vault's key, and gives it the old name only if no file has that name. If your file is back when you press the button, this is a save like any other, with the same check for changes by another program.

FerrisPass tries a failed save again until its changes are saved or discarded. Where the same save can never work, or you have to choose first, it tries again only after your next change or when you ask. While it waits, the retry keeps only a number and a timer, and nothing from the vault.

### Changing the master password

FerrisPass checks the current password first. The new one goes into the file with an ordinary save, and FerrisPass opens the written file with it before that file replaces the old one.

- If another program has changed the file in the meantime, the merged file gets the new password.
- If you have to choose first which version stays, the change does not wait for that. It fails, and the old password stays.
- If the save fails, the file, the open vault and Touch ID keep the old password. FerrisPass does not retry the change automatically.
- Once it has worked and Touch ID is on, the new password replaces the old one in the login keychain. If macOS refuses that, FerrisPass deletes the old one, and Touch ID is off. If macOS refuses that as well, FerrisPass says so until Touch ID is turned off or on again.
- A lock in the middle drops the typed password at once. If the change still goes through, Touch ID is off afterwards.

If the vault is synced, its former key stays in memory until the cloud has the file with the new password, or until a lock, because the copy there still needs it. After that, a copy with the old password is no longer accepted.

A new master password does not change copies that already exist. Backups, earlier versions in a cloud and files somebody has copied still open with the old one.

### Removing a vault

When you remove a vault in the settings, its file stays, here and in the cloud. FerrisPass deletes the rest in this order:

1. The master password in the login keychain. If macOS does not delete it, nothing else happens and the vault stays in the list.
2. The Microsoft sign-in, if no other vault on this Mac uses the same account. If macOS keeps it, the vault stays in the list and connected, and you can try again.
3. The sync settings.
4. What FerrisPass keeps on this Mac for the Security page: the notices that are [hidden on this Mac only](#hidden-notices), which marks in a private vault are your own, and the last day you have entered for somebody who leaves.

## The master password

### In memory

FerrisPass needs the master password once, at unlock, and drops it before the key is derived. While the vault is open, memory holds its SHA-256, which is the form KDBX uses. A copy of the password itself is kept longer in two cases:

- If you ticked "Enable Touch ID" while unlocking, it is kept until the vault is open or until a lock.
- If you change the master password of a vault with Touch ID, the new one is kept until it is in the file and in the login keychain, or until a lock.

The master password is never sent over the network. A cloud only gets the encrypted file. It is never written to disk either, with one exception: if you enable Touch ID for a vault, its master password goes into the [login keychain](#touch-id-and-the-login-keychain).

### While you type it

While a field for the master password has the focus, secure event input is on, so other programs do not see the keystrokes. It is turned off when the field loses the focus, when another window comes to the front, and when FerrisPass locks, quits or crashes with a Rust panic. If macOS refuses it, the window says so.

This holds on the unlock screen, in the settings window, in the setup window and on the page that [syncs a vault with a file in the cloud](#connecting-a-vault). The setup window is the one in which you make a new vault or open an existing one. There it covers the password of an existing vault, a password you make up for a new one and its repeat, and the five words as you type them back.

In the settings window you type the password to turn on Touch ID or to change the master password. It stays in its field until the step is done or you collapse it. Escape, going to another page, using another row, a lock, minimizing and closing the window empty the fields. Behind another window they keep what you typed, since that may be where you look the password up, but a password you had made visible is covered.

When a field for a master password is emptied, its memory is freed but not wiped. Only the five fields in which you type back the words are wiped. The strength of a new master password is checked once, when you submit it. The copies that `zxcvbn`, the library for that, makes of it are freed but not wiped either.

### Making a new vault

For a new vault FerrisPass makes a master password of five random words, or you choose your own. Then it offers an emergency sheet to print, on which you write the password by hand. That page can show the password once more, so that you can copy it down.

Until you leave that page, FerrisPass keeps in memory the five words, any it made before them, a password of your own and what you typed to repeat it. Then they are wiped. A lock, closing the window, quitting and a change of the master password in the settings wipe them earlier. The same holds when you make another vault while the main window is open.

Some copies are freed but not wiped:

- those made to draw the page
- those of the fields for a password of your own and for its repeat
- those in the accessibility tree, which has them only while a password is shown and VoiceOver is running
- those `zxcvbn` makes while it checks a password of your own as you type

The field for a password of your own is emptied when you leave its page, and the one for the repeat as soon as the repeat is right. The emergency sheet has an empty field for the password and never the password itself.

## Locking

### What a lock does

A lock closes every vault, whether it comes from you, the auto-lock or the Mac's own lock screen, and whether or not FerrisPass has a window. A vault with [changes that are not saved yet](#changes-that-are-not-saved-yet) is out of reach at once but leaves memory later. A lock also

- clears what FerrisPass has copied, if nothing newer is on the clipboard
- deletes the files made to sign in to SAP GUI
- turns off secure event input

Quitting deletes the files for SAP GUI too, even if you quit from the Dock or log out.

No lock asks about an entry you are still editing, and none waits for it. [What becomes of the entry](#an-entry-you-have-not-saved) is described below.

After a lock the main window shows the lock screen, and secure event input is on again while the password field there has the focus. A notice you have not closed yet shows there too, for example that a copy could not be deleted. It names vaults and folders, and nothing from inside a vault.

A window that is covered by others or is in the Dock is redrawn as well, so a capture of it shows the lock screen. The small picture in the Dock is not taken from there, so a lock covers it with a small lock screen that FerrisPass draws. It is the same for every vault and names none. A window that is still on its way to the Dock is covered within about a second of its arrival.

Closing the main window locks too, unless you turn that off in the settings. The vaults then stay open without a window until something else locks them. What the window showed is covered, and a master password you had typed there and not sent is dropped.

### An entry you have not saved

If FerrisPass locks while you are editing an entry, what you typed is kept. It waits in memory, encrypted, until that vault is unlocked and shown in the main window. The editor then opens again as it was. This holds for every lock.

For that, FerrisPass makes a random 256-bit key when an editor opens and the vault has none yet. The key is wrapped in a small KDBX file, which is never written to disk and opens only with the key of the vault. The settings for the key derivation are the vault's own. At the lock the entry is sealed with XChaCha20-Poly1305 and the random key is wiped. If an entry waited, the unlock brings the key back, and it seals again at the next lock.

After the unlock an entry can go on waiting, for example because another one is in the editor. If the vault gets another master password, key file or key derivation then, the entry is sealed again for those.

Somebody with a copy of the memory of a locked FerrisPass can try master passwords on the small file. Each try takes the key derivation that the vault had at the lock. This has three limits:

- A vault with [changes that are not saved yet](#changes-that-are-not-saved-yet) stays decrypted in memory with its key, and the entry can be read with that key.
- If FerrisPass locks while it is still wrapping or unwrapping the random key, both keys are in memory until that is done, about as long as an unlock takes.
- The KeePass library and the text fields do not wipe every buffer, so traces of the random key and of what you typed can stay in memory that was freed.

The changes are lost if

- you quit FerrisPass. The Quit command and the restart for an update warn you once and say how many entries wait. Quitting from the Dock, logging out and shutting down do not.
- FerrisPass locks before the random key is wrapped. That takes about as long as an unlock, from the moment the editor opens or the vault gets another master password, key file or key derivation. If it fails, for example because memory is short, FerrisPass tries again every 30 seconds
- the vault no longer opens with the master password and key file it had at the lock
- another vault is in the place of this one
- you remove the vault from the list. The question before that says so.

If you did not cause the loss yourself, a notice in the main window says what happened. A copy of the same vault, such as a backup you put back, counts as the same vault and gets the entry.

### Changes that are not saved yet

If the last changes of a vault are still being saved, a lock puts the vault out of reach at once, and it leaves memory when the save is done. If that save fails, FerrisPass tries again automatically where that can help. The vault then leaves memory with the first save that works, or when you discard the changes.

After a failed save you can unlock the vault again with its changes, whatever became of its file. Only the password and key file it had when it was locked do that, typed or through Touch ID, and no other vault becomes accessible with them.

### An encrypted copy

If a save has failed, "Save an encrypted copy…" writes the whole vault to a place you choose in the macOS save panel. It is a KDBX file with the same master password, key file and encryption settings, and a second file with all of your passwords. Changes you have not saved in the editor are not in it. FerrisPass does not delete the copy.

FerrisPass encrypts the copy in memory and opens it there once with that key. Then it writes it next to its place, readable only for you, and moves it there once all of it is on the disk. It never replaces a vault and never goes to the place of the vault's own file.

The vault still counts as not saved. FerrisPass says that your changes are in the copy only while a file of the same size and time is at its place.

A lock closes the panel and stops the writing. Encrypting or checking the copy cannot be stopped in the middle, so what it needs stays in memory until it ends, about as long as an unlock takes. The result is thrown away.

### An unlock in progress

An unlock or a merge that is computing a key when the lock comes cannot be stopped in the middle. The key made from the password and the key file, and the encrypted file, stay in memory until the computation ends. What it has decrypted is then thrown away and never opened.

The password is dropped before the computation begins. A copy of it that was kept to enable Touch ID, or to renew it with a new master password, is dropped at the lock.

### Auto-lock

FerrisPass locks after 4 minutes without input. You can change the time in the settings or turn this off. What counts as input:

- input in a FerrisPass window or in the Quick Access panel
- a press there with VoiceOver or another accessibility aid
- a global shortcut
- a click on the menu bar icon

By default, input in other apps counts only while the entry editor has changes you have not saved. FerrisPass then locks when neither FerrisPass nor the Mac has had input for the time you set, and at the latest one hour after the last input in FerrisPass. This lets you look something up while you fill in an entry without having to unlock again. Until then every open vault stays open, not only the one with the entry. If macOS cannot say when the last input was, or if you set an hour or more, only input in FerrisPass counts.

This moves only the lock. The clipboard is still cleared on time.

While a menu is open, FerrisPass cannot check the time. If the last check was more than 15 seconds ago when you close it, the next one also counts the time before that click. If nobody was there for long enough, FerrisPass locks.

Even if no vault is open, the auto-lock empties the password fields on the unlock screen and in the setup window, and [wipes a new master password](#making-a-new-vault).

### Locking when the Mac is idle

You can choose instead to lock after the Mac has been idle for 5, 15 or 30 minutes. FerrisPass then locks when the login session has seen no input for that long. If macOS cannot report that, FerrisPass uses its own idle clock with the same time.

With this setting, input in any app counts. So does input that a program posts as if it were typed or moved: FerrisPass when it types a sign-in, a presentation remote, remote-control software, or a tool that nudges the mouse to keep the Mac awake. While one of those runs, the Mac never looks idle. The vault then stays open until you lock it, the Mac sleeps or the screen locks. If that is not what you want, keep the default.

Going back to version 0.9.2 drops this setting, because 0.9.2 rewrites `settings.json` with only the fields it knows. If the auto-lock in FerrisPass is set to "Never", there is then no idle lock until you choose the idle time of the Mac again. Sleep and the lock screen still lock at once.

### Sleep and the lock screen

FerrisPass locks at once when the Mac or its display goes to sleep, the screen locks, the screen saver starts or somebody switches to another user, whatever the idle setting.

If FerrisPass missed that the Mac went to sleep, it locks when macOS reports that the Mac woke up. That report can come after you are back, so it spares two things:

- the open vaults, if you started the unlock of each of them less than 5 seconds before it
- an open Quick Access panel and the unlock screen behind it, if no vault is unlocked or being opened

With no vault open, that report still locks FerrisPass if a master password is typed on the unlock screen or in the setup window, or if the setup window has the words for a new one. It does not if you typed there, had the words made or started an unlock less than 5 seconds before, or if the Quick Access panel is open.

These 5 seconds, and the 30 seconds for [text typed into the locked panel](#while-quick-access-is-locked), include the time the Mac slept.

## Touch ID and the login keychain

Enabling Touch ID for a vault writes that vault's master password into your login keychain, under the service `ferrispass-biometric`. FerrisPass has no other way to unlock a vault without typing. The switch on the unlock screen says so in one line. A vault without Touch ID never has its password in the keychain.

The Touch ID prompt runs inside FerrisPass. It guards the moment FerrisPass reads the item, and not the item itself. macOS guards the item with the access control of the login keychain. That has these limits:

- Another program running as you can ask macOS for the item. On a standard setup macOS then shows a dialog for any program that is not FerrisPass, and you can deny it. So an arbitrary program cannot read the item silently, but it does not need your fingerprint either.
- The item is not bound to FerrisPass's code signature. The library FerrisPass uses for the keychain offers no safe way to do that for this kind of item, and FerrisPass does not do it by other means yet.
- Adding or removing a fingerprint in macOS does not turn Touch ID off for a vault. FerrisPass accepts every finger that macOS accepts.

You turn Touch ID off in the settings or with "Forget Touch ID" on the unlock screen. Both delete the item. If macOS does not delete it, FerrisPass says so, and Touch ID stays on. A [new master password](#changing-the-master-password) replaces what the item holds.

When you turn on Touch ID for the first vault, your Mac password does not work in its place until you allow that in the settings. Turning it on for another vault leaves that setting as it is.

### When FerrisPass asks for it

- The Touch ID prompt appears automatically only once the main window is in front, even when macOS has opened FerrisPass at login.
- In the Quick Access panel it starts only when you confirm with Return or click the unlock button. It never starts when the panel opens, while you type, when the panel comes back to the front, or again after macOS has withdrawn the prompt.
- The prompt you ask for in the panel says that your vaults are to be unlocked and does not name them. The one of the unlock screen in the main window names the vault's file, because that screen shows the vault's name itself.

## Quick Access and the menu bar icon

### While Quick Access is locked

The locked panel names no vault, no entry and no number of results. The same is true while a vault is being unlocked and when the file of a vault is missing.

Secure event input is on from the moment the panel gets the keyboard for as long as it has it, so other programs do not see even the first keystroke. If macOS refuses it, the panel accepts no text. The panel shows what you type only as dots. While the Touch ID dialog has the keyboard, secure event input is off and the panel accepts no keystrokes. It is on again as soon as the panel has the keyboard back.

The text you type is wiped

- 30 seconds after the first keystroke, even while the Touch ID dialog is up. If the Mac slept through that moment, it is wiped as soon as FerrisPass runs again.
- when you cancel, and when the panel closes
- when it looks like a password rather than a search: several words, and no match

If it is still there once Touch ID has unlocked the vault, it becomes the panel's search. Otherwise the search starts empty. It is never written to disk, to the log or to the list of recently used entries. It stays out of the accessibility tree and never reaches the clipboard, and none of the copy keys does anything while the panel is locked.

### What Quick Access shows

The preview shows dots for the password and the one-time code. It never gets either value, so neither reaches the screen or the accessibility tree, even when VoiceOver is running. For a card or a Wi-Fi network the preview says what the entry is. It shows neither the card's number, security code and PIN nor the network's name.

The panel keeps entry titles, user names and hosts out of its logs, out of its error messages about websites and SAP sign-ins, and out of the accessibility IDs of its result rows.

### What a press does

Anything in Quick Access that touches a secret, including the numbers of a card, waits for its row, and so does copying a user name or the name of a network. It acts only once the row has been selected and fully in view for 300 ms with no unlock in progress. A key pressed earlier than that is dropped, not carried out later. When a sync changes the selected entry or puts another in its place, the 300 ms start again. A copy that waits for the next one-time code has to meet the same conditions again when that code starts.

This holds for Return, the copy keys, the rows of the action list and clicks in the preview.

- While the action list is open, Return runs the row that the bar at the bottom names. A row runs only for the entry it was drawn for.
- A click counts from the moment the mouse button or the key went down, and a press by VoiceOver from the moment it arrives.
- One press does one thing. Return, Escape and the copy keys do nothing more while they are held down. The second click of a double click copies nothing unless the bar asked for it. If the first click closed the action list and a card appeared under it, the second click does not count for that card.
- While the keyboard is on a card or a button, Return presses that and nothing else.

Production systems have [a question of their own](#the-question-before-a-production-system).

### The menu bar icon

The menu bar icon keeps the names of vaults, their files, entry titles, user names and hosts out of its menu, out of the name and the value it has for assistive technology, and out of its logs. The menu says how many vaults are open and when they were last synced, but not which.

## The clipboard

### Copies FerrisPass clears

FerrisPass has copy actions of its own, which copy a value out of an entry for you. Each of these copies is marked as concealed and transient, and it stays on this Mac and out of Universal Clipboard. The two marks are a convention among clipboard tools, and macOS does not enforce it.

FerrisPass clears such a copy after the time you have set, and when it locks or quits. The default is 10 seconds. It never clears the clipboard if anything else has been copied since.

At launch FerrisPass clears a copy that an earlier run left behind, for example after a crash. It looks for one only if "Paste from Other Apps" is set to Always Allow for FerrisPass, and then it reads the types on the clipboard and never the contents. With any other setting it leaves the clipboard alone, so macOS never asks.

### Which copies these are

In the main window:

- a click on a value on the page of an entry, and the button beside it
- the copy commands in the menu of an entry and in the Edit menu
- ⌘C for the user name while no text field has the focus
- ⇧⌘C for the password, ⌥⌘C for the one-time code, ⇧⌘L for the address, and ⇧⌘U, the former key for the user name
- "Copy the previous one", next to the question whether you have changed a new password on the website or in the system too. It copies the password the entry had before.
- in the entry editor, the copy buttons beside the password, the numbers of a card and your own fields marked protected, and ⇧⌘C for the password or the PIN of a card. They copy what is in the field at that moment, hidden or not and saved or not, because a new password has to be changed on the website before you save it here.
- the copy button beside a value of an earlier version of an entry. Clicking the value copies nothing there, and no key does.
- a copy of either side on the Differences page

In Quick Access:

- ⌘C for the user name while no text is selected in the search field, ⇧⌘C for the password, ⌥⌘C for the one-time code and ⇧⌘L for the address
- Return, when the main action is to copy a password or a card number
- a click on a card of the preview
- the copy commands in the action list

On an entry for a payment card, the keys for the user name, the password and the one-time code copy its number, its PIN and its security code, if it has them. On a Wi-Fi network the key for the user name copies the network's name.

There is one more: a password that you have to enter in SAP GUI yourself, see [Signing in to SAP GUI](#the-launch-file). That copy stays for as long as a launch file would, or for the time you have set if that is longer.

### Copies FerrisPass does not clear

The standard editing commands on text you select in a field make ordinary copies, without the marks and without the clearing. That applies to ⌘C, ⌘X, the Edit menu and the menu of the field, in a search field and in the unprotected fields of the entry editor: name, user name, address, notes, the names of your own fields and the values of those not marked protected. In the fields of the password, the numbers of a card, the one-time code and your own fields marked protected, these commands copy and cut nothing. The key of the one-time code cannot be copied out of the editor at all. Cut does nothing in the search field of Quick Access.

What the window for [a copy in the cloud](#connecting-a-vault) puts on the clipboard is an ordinary copy too.

### ⌘C

⌘C never copies a password or a one-time code. It copies the user name of the selected entry, the number of a card or the name of a Wi-Fi network. In the main window it does so while no text field has the focus and no dialog is open. In a text field there it copies the text you selected, and nothing if you selected none. In Quick Access it copies the user name unless text is selected in the search field while that has the keyboard. Then it copies that text.

While a dialog is open in the main window, no copy key reaches the entry behind it.

### One-time codes

One-time codes are masked in Quick Access and in the main window, and are copied without being shown. Such a copy is cleared no later than when the code expires, whatever the timer is set to, even "Never".

If you ask for a copy in the last five seconds of a code, FerrisPass waits and copies the next code when it starts. These end the wait:

- Escape, another entry or a lock
- in Quick Access a new search or closing the panel
- in the main window the entry editor, or a dialog that opens over the entry
- anything copied in the meantime, in either window or in another app

So the code never replaces something that was copied after you asked for it.

### The time that is left

While a copy waits to be cleared, the open Quick Access panel shows the time left as a line under the search field. A click on the line clears the copy at once. So does "Clear now" in the bar at the bottom, which is there for as long as the clipboard holds a copy made by FerrisPass, including one that the timer never clears. The icon in the menu bar shows that the copy is there and how much of its time is left, and its menu has a command that clears it at once.

For this FerrisPass asks macOS whether the clipboard has changed. The panel asks once a second and whenever it is drawn. The menu bar icon asks once a second as long as FerrisPass's own copy is on the clipboard, even when that copy is never cleared. Both use only the change count and read neither the contents nor the types.

## The main window

### A press counts for what was on the screen

A press on an entry counts only when that entry, with the same buttons and the same question, was on the screen as the press began. Something that you did not bring up yourself, because it came with a sync or was underneath a dialog, accepts no press for its first 300 ms. While the lock screen is still fading over a vault, no key and no button acts on an entry. A question goes away with the list it was asked in, and holding down a key never answers one.

The same holds for the folder the keyboard is on in the sidebar, for a row of a menu and for the place you drop an entry on. A key pressed in the sidebar never deletes or changes the entry on the page, and a press in a menu answers no question that was open before.

### Deleting

An entry or a folder you delete goes to the trash of the vault, which KeePass calls the recycle bin. If the trash is switched off in a vault, FerrisPass leaves that setting as it is and asks before it deletes anything for good. The question says how many entries are deleted with a folder, and Return in the list never answers it. If a sync changes what is in the folder, its name or where it is, FerrisPass asks again. The question goes away once the trash is on. As long as the trash is on, a folder outside of it is never deleted for good.

### Addresses

In its list and on the page of an entry the main window shows at most the scheme, the host and the port of an address. If it cannot tell for certain which part is the host, it covers the whole address like a password. The browser gets an address as FerrisPass has read it and not as it was typed, so the host you see is the one that opens.

Some addresses are never opened, and neither the main window nor Quick Access names a host for them:

- one of more than 10,000 bytes
- one with an invisible character in it, such as a tab, a line break, a mark that turns the writing direction or a letter that is drawn as a gap
- one with a space before the `@` of a login
- one without `https://` that has a backslash before its first slash, because it is a login or a file share

The invisible characters that join the letters of a Persian word or the parts of an emoji are allowed after the host and nowhere else, and the browser gets them percent-encoded. An address from this list is never used to pick an app to type into, and FerrisPass fetches no icon for it.

### Covered fields

A custom field that is not marked protected is covered as well if its name or its value has one of the forms FerrisPass knows for passwords, tokens and the seeds of one-time codes. This is a guess and can miss a field. Only a field marked protected is covered for certain.

A new number, security code or PIN of a card is saved as a protected field. An entry that has one of them unprotected keeps it that way. On the page of a card the main window covers all three like a password, whatever the entry says about them.

Search finds no card by its number, security code or PIN, however the entry protects them. It finds a Wi-Fi network by its name, unless that is protected.

### Icons

FerrisPass does not trust an icon stored in a vault. It reads PNG and ICO only. From an ICO file it reads one picture, which has to be a PNG or an uncompressed BMP with 24 or 32 bits per pixel. Before anything is decoded, FerrisPass refuses

- an icon of more than 256 KiB
- an ICO with more than 32 pictures, or with one that lies outside the file or overlaps another
- an icon whose picture has more than 512 pixels on a side. In an ICO that is the picture that is read.

It decodes only the picture, and no color profile, text or animation stored with it. The icons of a vault share a fixed amount of work, and one that no longer fits into what is left is not decoded.

FerrisPass fetches website icons only when you ask for them in the settings of a vault. They come from DuckDuckGo, which then sees the host names of the entries that have no icon yet.

An icon is drawn no larger than it is and next to the entry's title, never in place of the title or the host. If FerrisPass refuses an icon, Quick Access shows the symbol for the kind of entry instead, and the main window a letter.

## The entry editor

### What it writes

The editor writes only the fields you changed. If the same field was changed elsewhere while the editor was open, or the entry was deleted there, nothing is written before you have answered. The question covers the other value of a password, a one-time code or a protected field with a fixed number of dots until you click its eye.

An extra field with the name of a built-in one, such as "Password", is refused, so it cannot replace that field without a question.

### What it shows and keeps

For this comparison FerrisPass keeps what the entry held when you opened the editor and what the fields were filled with. The password, the one-time code and the extra fields in these copies are overwritten in memory when the editor closes, when you save and when FerrisPass locks.

A hidden value is in its text field only from the moment you type over it or open its eye until the cursor leaves the field, and ⌘C and ⌘X do nothing there. The text field is emptied then, and when another takes its place. Every field is emptied when the editor closes or FerrisPass locks. The memory of the text fields is not overwritten.

- You can read the key of a one-time code while you type it. It is covered once the cursor leaves the field.
- A secret of several lines is never put into a text field. Its eye shows it as plain text on the page.
- The password generator shows the password it has just made until you close the generator, or earlier if an open eye would close then.
- The number of a card is shown, because people compare it with the card in their hand. Only the button beside it copies it. It is covered while another app is in front or a dialog lies over the editor.

An open eye closes when another app comes to the front, when a dialog opens, when FerrisPass locks, and after a minute unless you are in that field. The eye of a value from elsewhere closes after a minute in any case.

## Typing in and window titles

FerrisPass can type a user name and a password into another app, which KeePass calls Auto-Type. The shortcut for it is off until you turn it on in the settings under "Quick Access".

Typing needs one macOS permission, Accessibility. FerrisPass uses it for three things: to send the keystrokes, to read the title of the window in front when an attempt starts, and to ask which app has the keyboard before it types. macOS asks for the permission when you press the button for it in the settings, or when you have an entry typed with ⇧⌘T or a menu command and the permission is missing, and never by itself. FerrisPass does not use Screen Recording and never asks for it. The title is compared in memory, may be shown in the main window, and is not stored or logged.

FerrisPass types nothing unless you press one of the two shortcuts or choose the command for it in the menu of an entry or in the Edit menu. A page or an app cannot start it by changing its title.

### What the shortcut may type

The shortcut is ⌃⌥⌘V, or the one you choose.

- It picks an entry only by a window title that somebody has set for the entry in KeePassXC or KeePass, which call that an association, or by an app whose name is exactly the host in the entry's address. A title that only looks like the name of an entry never picks it, in any app. A window whose title FerrisPass cannot read, or that has none, matches no set title, not even `*`.
- In a browser it picks nothing, not even by a set title that matches. KeePass and KeePassXC do type there. A page chooses its own title and can copy any other, so the title does not tell which site gets the password. Check the address yourself, select the entry in FerrisPass and press ⇧⌘T.
- If more than one entry matches, it types nothing.
- It types nothing into a panel on top of the window. A panel can take the keyboard and leave the app behind it in front, as Spotlight does, and the entry was picked for that app.

These count as a browser: every app that macOS lists as able to open https addresses, any copy of it, the web apps that such a browser has saved to the Dock, every app that names http or https addresses in its own `Info.plist`, and a list of known browsers. If macOS gives no list, every app counts. Some of these apps are more than a browser, for example a terminal that can show web pages, a video player or a program for virtual machines. FerrisPass ignores set titles in them too.

### Typing the selected entry

You select an entry in the main window, press ⇧⌘T or choose the command in a menu, and have three seconds to click the place where the login should go. FerrisPass types into whatever has the keyboard then, even into a panel, for example the login window of an app in the menu bar. A small display counts the seconds and has a button that cancels. Pressing ⇧⌘T again cancels too, even when nothing could be typed at that moment. Once the typing has begun, the button is gone.

### While it types

FerrisPass never types into itself. The user name is one step and the password is another. Before each step FerrisPass checks that the same running app is still in front and that the keyboard has not moved to another app, and stops if it has. If a panel closes on the way, the app behind it does not get the rest.

Pressing either shortcut again does nothing during that time. Two logins at once would run into each other, and a password could end up in the field for the user name.

### The display over other apps

While another app is in front, a small display over it says what became of the typing, or that a password was copied for SAP GUI. Somebody may be sharing that screen, so it names no entry, no user name and no window title, only the app that came to the front if that ended the typing. It never has the keyboard, and it disappears when FerrisPass locks.

### What this does not cover

- A window title does not prove anything in other apps either. Every app chooses its own, and a program or a server you are connected to can set the title of a terminal window. Setting a window title on an entry says "type this password into any window with a title like this".
- An app that shows web pages in a window of its own, such as a sign-in page or an email, and is not registered for https addresses counts as an ordinary app. The page may set the title there.
- macOS cannot always say which app has the keyboard, for example when that app does not answer within half a second. FerrisPass then goes by the app in front, and a panel on top of it goes unnoticed.
- With ⇧⌘T or the command in a menu, you choose the entry and the place, and FerrisPass types without checking the page.
- The check between the steps compares the app and not the window or the browser tab, because sign-in pages change their title on the way. If you switch the tab while FerrisPass types, the rest goes into the new tab.

## Shortcuts and opening at login

While the settings record a new shortcut, pressing a FerrisPass shortcut opens no panel and types nothing. That includes a press that is still on its way when the recording ends. A lock ends the recording, so it never receives the keys of the master password.

FerrisPass refuses a shortcut that types a character on the keyboard layout in use or that most apps use themselves. The old one stays registered until macOS has accepted the new one.

When macOS opens FerrisPass at login, it shows no window, unlocks nothing and asks for nothing.

## Signing in to SAP GUI

### The launch file

FerrisPass passes a sign-in to SAP GUI in a file that only your macOS account can read. That file holds the password of the entry. The app deletes it after the time in the settings, which is 30 seconds unless you change it, and when it locks or quits. `ferrispass-cli` deletes its file after 10 seconds. After a crash a file can stay until FerrisPass runs again.

If the password has a character that this file cannot carry, SAP GUI starts without the password, and FerrisPass copies it for the logon screen. The rules for [the clipboard](#copies-ferrispass-clears) apply to that copy.

### The question before a production system

An SAP system counts as production if the role in its entry says so, or, without a role, if its system ID ends in P.

Before the first sign-in to such a system since the vault was unlocked, the main window or Quick Access asks. `ferrispass-cli launch` does not ask. The question names the system and the user SAP GUI gets. If the vault hides that user, neither window names the other user of the entry in its place, and the main window says that the user is hidden.

The main window and Quick Access share the answer until the vault locks. It belongs to the server, the instance, the system ID, the client and the user the sign-in goes to, whichever entry it was given on. Either window asks again once an entry leads somewhere else.

In the main window:

- No key and no click answers before the question has been on the screen for 300 ms. A question that is scrolled out of view is not on the screen.
- A key and a click count from when they went down. A Return key that is still held down from the first press answers nothing.
- A press that comes after a change nobody has seen yet does nothing. Any change of the vault, of the search or of the selection takes the question back.

In Quick Access the bar at the bottom asks, and the same press again is the answer. While the search is empty, the bar also asks before everything else that [waits for its row](#what-a-press-does), and before anything else Return would do, on a production system you have not picked since the panel opened. You pick one with the arrow keys, ⌘1 to ⌘9 or a click on its row. All this holds for Return, the copy keys, the rows of the action list and clicks in the preview.

- The answer counts once the question has been on the screen for 300 ms, never from a key that is held down, and only from the same press on the same entry.
- Another row, another key or command, any change of the vault and closing the panel take the question back. So does the keyboard leaving a card, if Return on that card had asked.

## Sync

### The Microsoft sign-in

Each Microsoft account has its own sign-in in the login keychain, under the service `ferrispass-sync` and the id Microsoft gives the account. So a private and a work account with the same address do not overwrite each other. If the sync settings hold something that cannot be such an id, FerrisPass ignores it.

FerrisPass 0.9.6 and earlier know only an item under the address of the account.

- A vault that knows its account never writes that item. It reads it once its own is gone or has expired, and uses it only if Microsoft names the same account for it.
- So 0.9.6 on the same Mac keeps using what it has stored there. A vault that was connected or signed in again with 1.0 needs a new sign-in in 0.9.6.
- A vault that does not know its account yet still writes the item under the address. The version after 1.0 stops that. Later versions still read the item for a while, for people who update to them straight from 0.9.6.

A sign-in is deleted as soon as no vault on this Mac needs it. Disconnecting a vault deletes it first, checks that it is gone, and only then deletes the sync settings. If macOS keeps it, the vault stays connected and says so. If the settings of any vault cannot be read, nothing is deleted. "Disconnect" in 0.9.6 does not know the item under the id and leaves it in the keychain.

Signing in again accepts only the account the vault has synced with before, and needs nothing from inside the vault. So a lock does not end it, even while you are still in the browser. Closing its window does, until you have signed in. Then the sign-in goes into the login keychain, and the token stays in memory only for vaults that are open.

### Connecting a vault

When you join a shared vault, the token of the sign-in is in memory while the pages for it are open. A lock and closing them end it, even while you are still in the browser. If you join a vault while others are open, it gets its token from the keychain when it is unlocked, and not from these pages. A pasted link goes to Microsoft Graph as text. FerrisPass never opens an address from it.

To make the first copy in a cloud, the vault has to be open. The token of the sign-in is in memory while the window for it is open. A lock and closing the window end it, even while you are still in the browser. If the vaults on this Mac sync with one Microsoft account, its sign-in is taken from the login keychain. A copy that has begun is finished, even after a lock. If the vault is disconnected before that, its settings and its sign-in for the copy are deleted, the copy stays, and a notice says where.

A new copy in OneDrive is the vault file as it is on disk, encrypted, and never replaces a file. It is uploaded to an address that Microsoft gives out for this one file and that works without a sign-in for anyone who has it. That address is only in memory. No error names it or the address behind a download.

The window for a copy can put three things on the clipboard: the code for the Microsoft sign-in page, the link to the file in OneDrive or SharePoint, and the text to pass on when an organization has to allow it. None of them opens anything, so these are ordinary copies that carry no marks and are not cleared. The code is valid for a few minutes. The browser opens only when you press a button that says so, and only with an https address.

If you sync a vault with a file that is in the cloud already, FerrisPass loads that file into memory and tries to open it with the key of the vault on this Mac. It takes that key from the open vault only once the file has arrived, not while a server is still being asked. Nothing is written, here or there, before you press "Sync". After that, the file in the cloud opens with the same password and key file as the vault on this Mac, and the page says so before you press.

If the file does not open, the page asks for its master password. What you type there is kept only while that page is open and the file has not opened with it. A lock, minimizing and closing the window and leaving the page empty the field. Behind another window it stays, and a password you had made visible is covered. As with the other fields, the copies the text field makes are freed but not wiped. The key that has opened the file stays in memory with the open vault until both files have the key of the vault on this Mac, and is dropped when FerrisPass locks.

### Private or shared

To tell a private vault in OneDrive from a shared one, FerrisPass asks Microsoft who has access to the file. It asks once after the vault was connected and once after each unlock, with the first sync that works. It asks again when a sync has brought a mark for a [hidden notice](#hidden-notices) into a private vault, and when a file that was shared no longer is. It asks only if the file lies in the OneDrive of the account that syncs it. For every vault in OneDrive or SharePoint, FerrisPass also asks whether the file is shared each time it checks for changes in the background.

Both responses can contain names and addresses of people. FerrisPass keeps only whether there is anybody else, in the sync settings of the vault, and writes nothing from the responses to a log.

After an unlock the vault is shown as private or shared as it was last time, and as shared if Microsoft has never been asked. Nothing you hide is written into it before Microsoft has said, since that unlock, that nobody else has access to the file. If somebody shares a folder above the file while the vault is open, FerrisPass may learn that only after the next unlock.

### When two copies differ

If both copies have changed the same password, key for one-time codes or passkey, or the same field that is or was hidden in one of them, the app asks you and merges nothing before you have answered. [`ferrispass-cli sync now`](#the-command-line) has a rule of its own. You are not asked about an entry that ends up in the trash if its versions show which secret was set later and the other one stays among them.

What only one copy has changed stays, whatever the clocks say. FerrisPass can tell that only if both copies still have a version of the entry in common. Without one the times decide. A secret then comes from the one copy that has changed since both were last the same, and you are asked if both have, or if that is not known. Everything else goes by the later time, and you are asked if the times cannot tell.

An entry that was changed in one copy and deleted for good in the other is not deleted.

FerrisPass writes markers into the plugin data of the vault, which KeePassXC shows: which versions were known when something was deleted for good, what somebody has answered, and what has stayed in the trash after a deletion elsewhere. They hold times and ids and never a value, nor anything a value could be tested against.

On the Differences page every secret of both sides is covered. Each side has its own eye. What it shows is covered again after 60 seconds, when you go to another question, when a dialog opens, when another app comes to the front, when FerrisPass locks, and when a sync brings another value. The key of a one-time code is neither shown nor copied.

All of this goes by the versions and times in the file, and that has limits. A password can still be replaced without a question if two changes fall into the same second, if the vault has kept too few earlier versions to show what was changed, or if another Mac uses FerrisPass 0.9.6 or earlier. Anyone who has the password of the vault can also write a marker that counts as an answer. [What a wrong clock can do](how-it-works/saving-and-syncing.md#what-a-wrong-clock-can-do) has the rest.

### The sync settings

The settings of a synced vault are a file on this Mac. They say when the vault and its copy in the cloud were last the same, and what you are being asked about, by the ids of the entries and folders. They hold no name and no value from inside the vault, but they do name the Microsoft account and both files. The next merge uses them to ask less. Without that time you are asked more often.

The time is ignored if it is in the future, if it belongs to another state of the file than the one the open vault is based on, or if the clock of this Mac was set back.

Anyone who can change that file can make FerrisPass take a new password for an old one. The new one is then among the earlier versions, if the vault keeps any.

The settings are deleted when you disconnect.

### What an error says

A sync error gives the status, what Microsoft calls the error and, from its sign-in, the first line of the explanation. That line can name your account. A word longer than 64 characters is left out, because it could be a token. A response that cannot be read is not quoted, and the address of an upload or download is not named. An iCloud Drive error gives only the number from macOS, because the text macOS has for it names files and folders.

The settings of a vault quote an error only if FerrisPass has no words of its own for it. They leave out that first line, accounts, paths and the names of libraries. Locking the vault removes the quote.

## The Security page

### What it compares

For this page and its number in the sidebar FerrisPass compares the passwords of all open vaults where they are in memory, when a vault is opened and after each change. The comparison is over before the window is drawn and leaves nothing behind. The page itself only gets titles, user names, dates and the reasons.

To estimate how easy a password is to guess, FerrisPass copies up to its first 100 characters, for sixteen passwords at a time. It overwrites each copy after its estimate, or without using it if the vault is closed before that. The library that estimates, `zxcvbn`, makes copies of parts of it that are freed but not overwritten.

Until the entry changes, FerrisPass keeps in memory whether the password is weak, fair or strong, with its length and the time of the last change. That belongs to the open vault and leaves memory with it. A lock drops it at once, even while the last changes are still being saved, and ends the estimates after the one in progress.

FerrisPass looks nothing up on the internet for this page, and the page says that it does not know whether a password was stolen. A locked vault is named as not checked.

### Hidden notices

A notice you hide on that page is marked in the entry of your own vault, in the field KeePass and KeePassXC use to leave an entry out of their checks. In a vault other people have access to, such a mark hides nothing, and what you hide there stays on this Mac. A mark that somebody else has set can come into a private vault with a sync. It counts only once Microsoft has said after that sync that nobody else has access to the file.

When somebody leaves who could open a shared vault, you can enter their last day, and FerrisPass lists the passwords they still know. That day is never in a vault. The files on this Mac are in `~/Library/Application Support/ferrispass/security`, one for each vault. They hold ids of entries and the day: no title, no name and nothing about a password.

## Files of an entry

A file attached to an entry leaves the vault only with "Save As…", and only to the place you choose in the macOS save panel. The panel says that the vault no longer protects it.

The name in the panel comes from the vault. FerrisPass removes whatever in it would lead to another folder, hide the file or make the name look like another one.

The file is written next to its final place, readable only by you, and moved there once all of it is on the disk. It replaces only the file macOS has asked you about, and never a vault or a file FerrisPass cannot look into. After an error nothing of it stays.

It gets the mark macOS puts on downloads, which names FerrisPass and the time and nothing else, so macOS asks before it opens a program that was in a vault. On a disk that cannot store such marks, the file has none.

A lock closes the panel and stops the writing, and the unfinished file is deleted. A crash in the middle of writing can leave the unfinished part behind, as `.ferrispass-….part` in that folder.

## Updates

The disk image you download by hand and an update that the running app installs are checked in different ways.

The disk image carries Apple's signature and notarization, which Gatekeeper checks on the first launch. Its minisign signature is a separate file in the release, which you can check yourself.

The app installs only a version newer than itself. It checks the minisign signature of the archive before it unpacks anything. It then checks the shape of the unpacked bundle, and not its Apple signature. Gatekeeper checks the replacement on the next launch, so a bundle that is not properly signed fails then and not at install time.

So an attacker needs the minisign key to push an update the app installs, and a Developer ID signature with Apple's notarization to get past Gatekeeper afterwards. Neither alone gets a malicious build both installed and running. But the release workflow on GitHub has the keys for both, so anyone who takes that over has them too.

The signed manifest also carries what FerrisPass says about the last versions, and whether one of them fixes a vulnerability. Only the manifest can make an update a "security update". The release notes cannot. These words are text on a page: the app takes no address, no command and no picture from them, leaves out what is too long or has invisible characters in it, and installs the update the same way whatever they say.

## The command line

`ferrispass-cli run --secret-fd` hands each secret to the program only on the descriptor you name, from 3 to 255. A number close to the limit on open files, which is 256 by default in a macOS shell, makes `run` fail after the unlock and before the program starts, with nothing handed over.

`--env` is for programs that cannot read a descriptor. You name the variable, and `run` prints a warning for each one. `run` never puts a secret into the program's arguments, a file, a log line or an error message, nor into its environment other than through `--env`.

The program gets the descriptors `--secret-fd` names, and not the one `--master-password-fd` was read from. Other descriptors the caller passes on are up to the caller.

The Touch ID prompt of `run` names

- the program and the vault by their file names. A name that is longer than 40 characters or has anything but ASCII letters, digits, `.`, `_` and `-` becomes "a program" or "a vault".
- the entry by its UUID
- each field by its kind

It shows no other text from the command line.

`entry secret --reveal` prints only to a terminal.

Where both copies of a vault have changed a secret and it is known when, `ferrispass-cli sync now` takes the later one without asking and lists what it took. With `--ask-all`, or if the times are not known, it needs your answer.

[The command line](cli.md) describes all of it.

## Damaged and hostile vault files

Anybody who can write to the place where a vault is stored can replace the file, and anybody who knows the password of a shared vault can put anything into it. FerrisPass may refuse such a file, but it must not quit, hang or run out of memory over it.

### What is refused

A file of more than 250 MB is not read, neither as a vault nor as a key file. A folder or a pipe is no key file either.

Before it starts to compute the key, FerrisPass refuses a header that asks for more than 1 GiB of memory, for Argon2 settings that take more than about 80 seconds on a Mac with Apple silicon, or for more than a billion rounds of AES-KDF. If the Argon2 settings take more than a few seconds, you are asked first.

A file may unpack to 512 MB more than its own size. The entries, folders, fields and tags in it may need about 768 MB of memory, which is enough for 130 MB of text besides attachments and earlier versions. A vault with more than that is not opened, and the message says that it is too large and not that it is damaged. The same limits apply before saving, so a vault that was saved can be opened again.

If the file cannot be read at all, the error says that it is damaged, and the file is not changed. The error quotes nothing from inside the file, and neither does the command line or a message about a sync.

### What is repaired or left out

- Folders can be nested 126 deep, like the groups of KeePass. If a sync or a restored folder would go deeper, the folders that are too deep move to the top of the vault, or stay in the trash if they are in there.
- A time that is cut off or outside the years 1 to 9999 becomes the nearest one KeePass can hold, and is saved like that with the next change.
- If two entries or folders have the same id, one of them gets a new one.
- A one-time code link with impossible numbers gives no code. An icon that breaks the [rules for icons](#icons) is not drawn, and a letter or a symbol appears in its place. Both stay in the file as they are.
- Passwords are encrypted one after the other over the whole file. All of them are decrypted before anything in the file is left out, so that one unusable part does not change the passwords after it.

### Very long values and very full entries

The search, Quick Access and the check for the kind of an entry use only the first 10,000 bytes of a very long value, and a list shows less than that. The whole value is still there and is what you copy. All tags of an entry together have the same limit there, and a tag that does not fit is left out.

A sign-in to SAP GUI reads the same part of each field as the row and the question before a production system. If a field it depends on is longer than that, there is no sign-in, and the main window names the field.

An entry can neither be edited nor duplicated in the window if it has more than 1,000 tags, extra fields or files, more than 1 MB of text, or files of more than 1 GB together. A file that has several names in the entry counts once for each of them.

The main window shows the first 1,000 extra fields and says that there are more. It hides a value of more than 100,000 bytes and an address of more than 10,000 like a password, because only the whole of it shows that it is no secret.

### What this does not cover

A file made for the purpose can still be slow to open, to merge or to scroll through. FerrisPass also cannot tell who changed a vault. Somebody with the password can change or delete entries like you can.

## Cryptographic summary

| Surface | Algorithm | Where the key is |
|---|---|---|
| Vault file | what the header of the .kdbx names | derived from the master password |
| Key derivation | what the header names: Argon2d, Argon2id or AES-KDF | the parameters are in the file |
| Entry that waits behind a lock | XChaCha20-Poly1305 | random, wrapped in a KDBX file in memory with the key of the vault |
| Microsoft sign-in | none, stored as received | macOS Keychain, service `ferrispass-sync` |
| Signature of an update | minisign, Ed25519 | public key in the app, private key with the maintainer and in the secrets of the release workflow on GitHub |
| Download of an update | TLS, `reqwest` with rustls | root certificates of the system |
| Signature of the app | Apple Developer ID and notarization | with the maintainer and in the same secrets, under a certificate from Apple |

A vault keeps the cipher its file already had. New files of KeePassXC and KeePass 2 use AES-256. AES-KDF is the older key derivation that KDBX 3 files use.

The parameters of the key derivation come from the file, so they are only as strong as the program that wrote it made them. FerrisPass refuses a header that asks for more memory than it will allocate, but it does not strengthen a weak one. A vault made by FerrisPass starts with Argon2id, 64 MiB, 100 passes and 4 lanes, which takes about a second on an M3 Pro.

If the copy in the cloud asks for more work than FerrisPass accepts without asking, the sync waits until you have allowed it. The vault on this Mac then gets the same settings. Weaker ones never come in with a sync.

## Unsafe code

The crate denies `unsafe_code`. The places below opt in, each for a system API that FerrisPass's dependencies offer no safe way to call. `tests/architecture.rs` keeps the same list and fails when an opt-in appears or disappears without it. New `unsafe` code goes only into a module of its own under `src/platform/`, with the reason in the module header.

Under `src/platform/`:

- `secure_input.rs` turns Carbon's secure event input on around the fields for a master password. A guard releases it when the field loses the focus, when another window comes to the front, and when FerrisPass locks, quits or panics.
- `front_window.rs` is for [typing in](#typing-in-and-window-titles). Accessibility calls read the title of the window in front and ask which app has the keyboard, each with a time limit. One CoreGraphics call tells whether an app has a window on the screen at all. What they return is checked for its type before it is used.
- `system_idle.rs` has one CoreGraphics call that reads the seconds since the last input in the login session, for the lock when the Mac is idle.
- `keyboard.rs` has Carbon calls that read what a key types on the keyboard layout in use and which shortcuts macOS has switched on, so that the shortcut fields can refuse one that types a character. They read when a field asks, and change and register nothing.
- `login_item.rs` sends messages to `SMAppService` that ask for the state of the login item, register it, remove it and open System Settings. One more goes to the Apple event of the launch and tells whether a login opened FerrisPass. It registers only when you turn on "Open at login" in the settings, or leave the last page of the first setup with that switch on. The page shows the switch, and it is on until you turn it off.
- `status_item.rs` declares and initializes the Objective-C click target of the menu bar icon and sets the target and action for the button and each menu row. AppKit cannot check that the target responds to the selector. It also sets the button's accessibility value, which AppKit takes as an object of any class.
- `paper.rs` prints the emergency sheet. CoreGraphics and CoreText calls make a PDF in memory, measure text and draw it. An AppKit call opens the print dialog over a window, with an Objective-C object that is told whether something was printed.
- `save_panel.rs` has the one AppKit call that closes the panel for saving a file of an entry or an encrypted copy when a lock comes, and the dialog for a key file when its answer is no longer needed. The binding marks it `unsafe` because it takes any object as its sender. It gets none.
- `secret_fd.rs` is for `ferrispass-cli run --secret-fd`:
  - `fcntl` with `F_GETFD` only reads the flags of a descriptor. Before anything is unlocked, it checks that the one the master password is read from is open.
  - `fcntl` with `F_DUPFD_CLOEXEC` moves the read end of each secret's pipe above the descriptors the program gets.
  - `dup2` and `close`, between fork and exec, put it on the descriptor the program reads and close the one the master password was read from.
  - While the program runs, a signal handler passes SIGINT and SIGTERM on with `kill`. `sigaction` sets and removes it.

In other places:

- `src/biometric/macos.rs` uses LocalAuthentication, whose bindings mark ordinary calls `unsafe`: creating the context, `evaluatePolicy` for the Touch ID prompt, and reading the error in its reply.
- `src/session_lock.rs` has an Objective-C observer for the notifications about the screen lock, sleep and a switch of the user, so that the vault locks when the Mac does.
- `src/update/macos_installer.rs` calls `renamex_np` with `RENAME_SWAP`. It swaps the old and the new app bundle in one step, so an interrupted update never leaves you with neither.
- `src/launch/tempfile.rs`, `process_uid`, calls `getuid` to check that the folder for launch files belongs to the current user.
- `src/keepass/document.rs`, `publish_new_no_clobber`, calls `renamex_np` with `RENAME_EXCL`. It puts a new vault file, or a file saved out of an entry, in place without replacing a file that appeared in the meantime.
- `src/keepass/document.rs`, `macos_full_sync`, calls `fcntl` with `F_FULLFSYNC`, so that a saved vault is on the disk and not only in the drive's cache.
- `src/sync/icloud.rs`, `platform`, resolves a stored bookmark and uses the URL that `NSFileCoordinator` hands to its block, for vaults in iCloud Drive. The bindings mark both `unsafe`.
