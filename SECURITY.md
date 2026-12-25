# Security Policy

FerrisPass handles secrets people consider sensitive enough to never lose and never expose - credentials, TOTP seeds, OAuth refresh tokens. We take vulnerability reports seriously and respond fast.

## Reporting a vulnerability

**Please don't open a public issue for security problems.** A public issue makes the bug exploitable for the days/weeks before a patch ships.

Instead, use **GitHub's private vulnerability reporting**:

1. Go to https://github.com/elias-tilegant/ferrispass/security/advisories/new
2. Describe the issue, ideally with a minimal reproduction
3. We acknowledge within 72 hours, target a fix within 14 days for high-severity issues

If GitHub is unavailable to you, email a brief description to the address listed on the maintainer's GitHub profile and we'll move the conversation to a private channel.

## What counts as a vulnerability

In scope:

- **Vault decryption / re-encryption flaws** - incorrect KDBX 4 parsing, weak key derivation parameters, plaintext leakage on disk
- **Credential exfiltration** - any path where a malicious .kdbx, malicious favicon URL, or malicious SharePoint response could read out secrets the running process holds
- **A vault file that stops the app** - a damaged or prepared .kdbx or .kdb that makes FerrisPass quit, hang or run out of memory (see "Damaged and hostile vault files")
- **OAuth token handling** - refresh tokens leaking outside the macOS Keychain, access tokens persisting beyond their TTL
- **Update mechanism** - bypassing the minisign signature check, downgrade attacks, replay attacks against the manifest endpoint
- **Build supply chain** - compromise paths through our pinned dependencies (`keepass-rs` fork in particular) or the GitHub Actions release pipeline
- **macOS Keychain access** - incorrect ACLs that allow other apps to read FerrisPass-owned items
- **Clipboard** - a secret that one of FerrisPass's own copy actions puts on the clipboard without the concealed, transient and current-host markers, or that stays behind after the clear timer, a lock, quit or launch. Which copy actions count, and when FerrisPass looks at launch, is in the security contract below
- **The CLI descriptor** - a secret that `ferrispass-cli run --secret-fd` hands to a program and that FerrisPass also puts somewhere else: into the program's arguments or environment, a file, a log line or an error message; or a Touch ID prompt for `run` that shows text from the command line other than what the security contract below allows

Out of scope (will be acknowledged but won't be patched as security issues):

- Risks from a compromised host OS - we trust macOS to be honest about which app is asking for Keychain items
- Hardware key-loggers, screen recorders, evil-maid attacks on a laptop the attacker has physical access to
- Memory-dump attacks on a running unlocked vault - the decrypted entries and the composite key are unavoidably in process memory while you're using the app. The master password itself is not: it is reduced to its SHA-256 at unlock, which is the only form KDBX uses. That hash still opens this vault, so the gain is narrow and worth stating plainly: what a dump does not yield is the password itself, which is the thing people reuse elsewhere. The exception is the login keychain when you enable Touch ID
- Brute-force against weak master passwords - this is a user-side issue, not a FerrisPass bug
- Denial of service against the update endpoint (GitHub's problem)

## Security contract

What FerrisPass promises from the release in the second column on. A build that breaks one of these has a vulnerability in the sense above.

| Rule | Since |
|---|---|
| Every secret you copy with one of FerrisPass's own copy actions goes through one clipboard path: concealed, transient, this Mac only, cleared after the timer, at lock, at quit and at launch; only unchanged clipboard contents are ever cleared, and the launch check reads types, never contents. The launch check only looks when "Paste from Other Apps" is set to Always Allow for FerrisPass; with any other setting it leaves the clipboard alone, so macOS never asks | the redesign release |
| While a master password field has focus, on the unlock screen, in the new settings window or in the first start, secure event input is on, so other programs do not see the keystrokes; it is released on blur, window deactivation, lock, quit and panic. In the first start that is the password of an existing vault, a password you make up for a new one and its repeat, and the five words you type from memory. Where macOS refuses it, the settings window and the first start say so | the redesign release |
| A lock closes every vault and takes with it what FerrisPass copied, if nothing newer is on the clipboard, the files that carry a sign-in to SAP GUI, and secure event input, whether you lock, the auto-lock does or the Mac's own lock screen, and whether or not FerrisPass has a window. The main window then shows the lock screen, and secure event input is on again while the password field there has focus. A vault whose last changes are still being saved is out of reach at once and leaves memory when the save is through. If that save fails, FerrisPass tries again by itself where that can help, and the vault leaves memory with the first try that works or when you discard the changes. A vault that needs you for that, because the same thing was changed in its file, can be unlocked again with its changes: only the password and key file it had when it was locked do that, by hand or through Touch ID, and no other vault becomes accessible with it. An unlock or a merge that is computing a key when the lock comes cannot be stopped in the middle: the key made from the password and the key file, and the encrypted file, stay in memory until the computation ends, and what it decrypted is then thrown away unopened. The password is dropped before that computation begins, and a copy of it kept to enable Touch ID, or to renew it with a new master password, goes at the lock. Quitting deletes the files for SAP GUI as well, also from the Dock or when you log out | the redesign release |
| A save never replaces bytes that FerrisPass has not read. If another program changed the file, the save reads it with the vault's own key, merges both sides and replaces exactly what it read. A file with another password or key file, a damaged one, one in an older format, one larger than 250 MB, one with more in it than FerrisPass opens and one that costs more to unlock than you have allowed are neither merged with nor replaced. What was read leaves memory with the try. Only while the question which version stays is on the screen is it kept; without a visible main window there is no question, and a lock takes it away. A failed save is tried again until its changes are saved or discarded, except where the same save can never work or you have to choose first: that one only when you ask; what waits for the next try is a number and a timer, and nothing out of the vault | the redesign release |
| A new master password goes into the vault's file with an ordinary save, once the current one was checked, and FerrisPass opens the written file with it before that file takes the place of the old one. If another program changed the file meanwhile, it goes in with the merge, or with the save after you chose which version stays; if you close that question or lock before you choose, the old password stays. If the save fails, the file, the open vault and Touch ID keep the old password, and nothing tries the change again by itself. Once it worked, the login keychain holds the new password or none; where macOS refuses to delete the old one, FerrisPass says so until Touch ID is turned off or on again. A lock in the middle takes the typed password at once, and Touch ID is off afterwards. If the vault is synced, its former key stays in memory until the cloud has the file with the new one or a lock comes, because the copy there still needs it; after that a copy with the old password is not let in any more | the redesign release |
| Removing a vault in the settings deletes its master password from the login keychain first, and if macOS does not do that, nothing else happens and the vault stays in the list. Then the Microsoft sign-in goes if no other vault on this Mac uses the same account, and after it the sync settings. If macOS keeps the sign-in, the vault stays in the list and connected, and the same can be tried again. Last goes what FerrisPass keeps on this Mac for its page Security: the notices that are hidden here only and the last day of somebody who leaves. The vault's file stays, here and in the cloud | the redesign release |
| Each Microsoft account has its own sign-in in the login keychain, under the id Microsoft gives the account, so a private and a work account with the same address no longer overwrite each other. An id in the sync settings that cannot be one is ignored. FerrisPass 0.9.6 and earlier know only an entry under the address. A vault that knows its account never writes that one. It reads it once its own is gone or has run out, and uses it only if Microsoft names the same account for it. So 0.9.6 on the same Mac goes on with what it has left there, and a vault that was connected or signed in again with 1.0 needs a new sign-in in 0.9.6. A vault that does not know its account yet still writes the entry under the address; the version after 1.0 stops that. Reading it stays longer than writing it, for whoever goes from 0.9.6 straight to a later version. A sign-in goes as soon as no vault on this Mac needs it. Disconnecting a vault deletes it first, looks whether it is gone, and only then deletes the sync settings, so if macOS keeps it, the vault stays connected and says so. If the settings of any vault cannot be read, nothing is deleted. "Disconnect" in 0.9.6 does not know the entry under the id and leaves it in the keychain | the redesign release |
| The entry editor writes only the fields you changed. If the same field was changed elsewhere while the editor was open, or the entry was deleted there, nothing is written before you have answered. The question covers the other value of a password, a one-time code or a protected field until you click its eye, and gives it a fixed number of dots. An extra field with the name of a built-in one, such as "Password", is refused, so it can't replace that field without a question. For the comparison FerrisPass keeps what the entry held when you opened the editor and what the fields were filled with. Its password, one-time code and extra fields are overwritten in memory when the editor closes, when you save and at a lock | the redesign release |
| New `unsafe` code lives only in audited modules under `src/platform/`, listed under [Unsafe code](#unsafe-code) | the redesign release |
| Activity for the auto-lock is input in a FerrisPass window, in the quick access panel, a global shortcut or a click on the menu bar item, and nothing that happens in other apps | the redesign release |
| A press of a FerrisPass shortcut while the settings record a new one opens no panel and types nothing, also when it is still on its way as the recording ends. A lock ends the recording, so the keys for the master password never go to it. FerrisPass refuses a shortcut that types a character on the keyboard layout in use or that most apps use themselves, and the old one stays registered until macOS has accepted the new one | the redesign release |
| Opened at login, FerrisPass shows no window, unlocks nothing and asks for nothing. Touch ID comes up on its own only once the main window is in front | the redesign release |
| In the quick access panel, Touch ID starts only when you confirm with Return or click the unlock button; never when the panel opens, while you type, when it comes back to the front, or again after macOS withdrew the prompt | the redesign release |
| If you choose to lock after the Mac has been idle instead, FerrisPass locks when the login session has seen no input for that long, counting input from any program, and falls back to its own idle clock with the same threshold when macOS cannot report it; sleep, the lock screen and the screen saver lock at once as before | the redesign release |
| If FerrisPass missed that the Mac went to sleep, it locks when macOS reports that the Mac woke up. That report spares two things, because it can come after you are back: the open vaults, if you started the unlock of each less than 5 seconds before it, and, with no vault unlocked or being opened, an open quick access panel and the unlock screen behind it. A master password that is typed on the unlock screen or is on the pages of the first start goes as well, unless you typed at it or started an unlock less than 5 seconds before, or that panel is open. Both times, the 5 seconds and the 30 seconds for text typed into the panel, include the time the Mac slept | the redesign release |
| `ferrispass-cli run --secret-fd` hands each secret to the program only on the descriptor you name, from 3 to 255 (one close to the limit on open files, 256 by default in a macOS shell, makes `run` fail after the unlock and before the program starts, with nothing handed over), or through the explicit `--env` fallback, which names the variable and warns once, and never puts it into the program's arguments, a file, a log line or an error message, nor into its environment other than through `--env`. The started program gets the descriptors `--secret-fd` names and not the one `--master-password-fd` was read from; other descriptors the caller passes on stay the caller's choice. Its Touch ID prompt names the program and the vault by their file names (as "a program" and "a vault" when a name is longer than 40 characters or has anything but ASCII letters, digits, `.`, `_` and `-`), the entry by its UUID and each field by its kind, and shows no other text from the command line. `entry secret --reveal` prints only to a terminal | the redesign release |
| The quick access panel keeps entry titles, user names and hosts out of its logs, its website and SAP sign-in errors and the accessibility IDs of its result rows. While it is locked it names no vault, no entry and no number of results, not while a vault is being unlocked and not when the file of one is gone. The Touch ID dialog, which macOS draws once you ask for it in the panel, says that your vaults are to be unlocked and does not name them; the one of the main window's unlock screen, which shows the vault's name itself, names the vault's file. The menu bar item keeps the names of vaults, their files, entry titles, user names and hosts out of its menu, out of the name and the value it has for assistive technology, and out of its logs. The menu says how many vaults are open and when they were last synced, not which | the redesign release |
| The quick access preview shows dots for the password and the one-time code and never gets either value, so neither reaches the screen or the accessibility tree, even when VoiceOver is running. While the panel is locked, the text you type stays out of the tree too | the redesign release |
| Command-C never copies a password or a one-time code. In quick access it copies the user name of the selected entry or, with text selected in the search field while that has the keyboard, that text. In the main window it copies the user name of the selected entry while no text field has focus and no dialog is open. In a text field there it copies the text you selected, and nothing if you selected none. Selected text is an ordinary copy. Passwords have Shift+Command+C and one-time codes Option+Command+C. While a dialog is open in the main window, no copy key reaches the entry behind it. While the quick access panel is locked, none of these keys does anything, and what you typed there reaches no clipboard | the redesign release |
| In quick access, nothing that touches a secret, and no copy of a user name, acts on a row before that row has been selected and fully in view for 300 ms with no unlock under way; an earlier key is dropped and not made up for later. A copy that waits for the next one-time code has to meet the same again when that code starts. Before a sign-in to a production system the bar at the bottom asks, with the system and the user in it, and the same press again is the answer; after that neither window asks again about that system until its vault locks. While the search is empty, all of the above and anything else Return would do ask in the same way on a production system you have not picked with the arrow keys, Command+1 to Command+9 or a click on its row since the panel opened. The answer counts once the question has been on the screen for 300 ms, never from a key that is held down, and only from the same press on the same entry; another row, another key or command, any change of the vault and closing the panel take the question back, and so does the keyboard leaving a card when Return on that card had asked. A click counts from when the mouse button or the key went down, not from when it is let go, and a press by VoiceOver from when it comes. This holds for Return, the copy keys, the rows of the action list and clicks in the preview, and each of them passes the same check. When a sync changes the selected entry or puts another in its place, the 300 ms start again. While the action list is open, Return runs the row that the bar names. A row runs only for the entry it was drawn for. One press does one thing: Return, Escape and the copy keys held down do nothing more until they are let go, and the second click of a double click copies nothing unless the bar asked for it, and a card that appears because the first click closed the action list never takes the second. While the keyboard is on a card or a button, Return presses that and nothing else | the redesign release |
| One-time codes are masked in quick access and in the main window, and are copied without being shown. A copy asked for in a code's last five seconds waits and takes the next code when it starts, unless something ends the wait: Escape, another entry, a lock, in quick access also a new search or closing the panel, in the main window also a dialog that opens over the entry, or anything copied meanwhile, in either window or in another app. The code never takes the place of what was copied after you asked for it. The copy is cleared when the code ends at the latest, whatever the clear timer is set to, also at Never | the redesign release |
| In its list and on the page of an entry the main window shows at most the scheme, the host and the port of an address. When it cannot tell for certain which part is the host, it covers the whole address like a password. The browser gets an address as FerrisPass has read it, not as it was typed, so the host you see is the one that opens. An address of more than 10,000 bytes, one with an invisible character in it, such as a tab, a line break, a mark that turns the writing direction or a letter that is drawn as a gap, and one with a space in front of the `@` of a login is never opened, and neither the main window nor quick access names a host for it. The same goes for a text without `https://` that has a backslash in front of its first slash, which is a login or a file share. The signs that join the letters of a Persian word or the parts of an emoji may stand behind the host, where the browser gets them written as `%`, and nowhere else. None of these picks an app for Auto-Type, and FerrisPass asks for no icon with it. A custom field that is not marked protected is covered as well when its name or its value has one of the forms FerrisPass knows for passwords, tokens and the seeds of one-time codes. Such a guess can miss one: only a field marked protected is covered for certain | the redesign release |
| Before the first sign-in to a production system since the vault was unlocked, the main window asks. Quick access and the main window share the answer: it belongs to the server, instance, system ID, client and user the sign-in goes to, whichever entry it was given on, and either window asks again once an entry leads somewhere else. The question names the user SAP GUI gets. Where the vault hides that one, it says that the user is hidden and does not name the other user of the entry. No key and no click answers before the question has been on the screen for 300 ms, and one that is scrolled out of view is not on the screen. A key and a click count from when they went down, and a Return key that is still held down from the first press answers nothing. A press that comes after a change nobody has seen yet does nothing, and any change of the vault, of the search or of the selection takes the question back | the redesign release |
| In the main window, a press on an entry counts only when that entry, with the same buttons and the same question, was on the screen as the press began. What came there by itself, by a sync or under a dialog, takes no press for its first 300 ms, and while the lock screen still fades over a vault no key and no button uses an entry. A question ends with the list it was asked in, and no key that is held down answers one. The same holds for the folder the keyboard is on in the sidebar, for a row of a menu and for the place an entry is dropped on. A key pressed in the sidebar never deletes or changes the entry on the page, and a press in a menu answers no question that was open before. An entry or a folder you delete goes to the vault's recycle bin. Where that is switched off, FerrisPass leaves the setting as it is and deletes for good only after a question, which Return in the list never answers and which says how many entries go with a folder. When a sync changes what is in that folder, its name or where it is, the question is asked anew, and it goes once the recycle bin is on. Until then a folder outside the recycle bin is never deleted for good | the redesign release |
| An icon stored in a vault is treated as foreign image data. FerrisPass reads PNG and ICO only, and of an ICO one picture, which has to be a PNG or an uncompressed BMP with 24 or 32 bits a pixel. Before it decodes anything it refuses an icon of more than 256 KiB, an ICO with more than 32 pictures or with one that lies outside the file or overlaps another, and an icon whose picture, in an ICO the one that is read, has more than 512 pixels on a side. It decodes the picture alone, not a color profile, a text or an animation stored with it. The icons of a vault share a fixed amount of work, and an icon that no longer fits into what is left of it is not decoded. It draws the icon no larger than it is and next to the entry's title, never in place of the title or the host. An icon it does not take is not drawn: the panel shows the glyph of the entry's kind, the main window a letter | the redesign release |
| For the page "Security" and its number in the sidebar FerrisPass compares the passwords of all open vaults where they are in memory, when a vault is opened and after each change. The comparison is over before the window is drawn and leaves nothing behind, and the page itself only gets titles, user names, dates and the reasons. To estimate how easy a password is to guess, FerrisPass copies up to its first 100 characters, for sixteen passwords at a time, and overwrites each copy after its estimate, or unused when its vault is closed before that. The library that estimates, `zxcvbn`, makes copies of parts of it that are freed and not overwritten. Until the entry changes FerrisPass keeps in memory whether the password is weak, fair or strong, with its length and the time of the last change. That belongs to the open vault and leaves memory with it; a lock drops it at once, also while the last changes are still being saved, and ends the estimates after the one under way. Nothing is looked up on the internet, and the page says that it does not know whether a password was stolen. A vault that is locked is named as not checked | the redesign release |
| A notice you hide on that page is marked in the entry of your own vault, in the field KeePass and KeePassXC use to leave an entry out of their checks. For a vault from SharePoint the mark stays on this Mac, and so does the last day of somebody who leaves, so nobody else can read either in the vault. The file, one for each vault in `~/Library/Application Support/ferrispass/security`, holds ids of entries and the day: no title, no name and nothing about a password | the redesign release |
| A file of an entry leaves the vault only with "Save As…" and only to the place you choose in the panel of macOS, which says that the vault no longer protects it. The name comes out of the vault, so FerrisPass takes out of it what would lead to another folder, hide the file or make it read as something else. The file is written beside its place, readable for you alone, and moved there once all of it is on the disk. It replaces only the file macOS has asked you about, and never a vault or a file it can't look into. After an error nothing of it stays. It gets the mark macOS puts on downloads, with FerrisPass as the app and the time and nothing else, so macOS asks before it opens a program that was in a vault. A disk that keeps no marks gets the file without it. A lock closes the panel and stops the writing, and what was begun is deleted. A crash in the middle of writing can leave the part behind, as `.ferrispass-….part` in that folder | the redesign release |

In the clipboard rule, FerrisPass's own copy actions are the ones that copy a value out of an entry for you: the copy buttons at the bottom of an entry's details and a click on its username, password, one-time code or a custom field there; Copy Username, Copy Password, Copy One-Time Code and Copy URL in an entry's context menu and in the Edit menu; Cmd+C for the username while no text field has focus; and Cmd+Shift+C for the password, Cmd+Option+C for the one-time code, Cmd+Shift+L for the URL and Cmd+Shift+U, the former key for the username. "Copy the previous one", which stands next to the reminder that a new password still has to be changed on the website or in the system, copies the password the entry had before and is one of them too. So is the copy button beside a value of an earlier version of an entry; there a click on the value copies nothing, and no key does. The standard editing commands on text you select in a field are not among them. Text you select in one of the entry editor's unprotected fields (title, username, URL, notes, custom field names and the values of custom fields not marked protected) and copy or cut with Cmd+C, Cmd+X, Edit > Copy, Edit > Cut or the field's context menu is an ordinary copy, as it always was: it does not go through this path, carries none of the markers and is not cleared. The same goes for text you select in a search field and copy. The password, the TOTP secret and the values of custom fields marked protected can't be copied or cut out of the editor at all. In quick access, the same clipboard rule covers Cmd+C for the user name while no text is selected in the search field, Cmd+Shift+C for the password, Cmd+Option+C for the one-time code and Cmd+Shift+L for the address. It also covers Return when the main action is Copy password, a click on a card of the preview, and the copy commands in the action list. Cut does nothing in the quick access search. While a copy waits to be cleared, the open quick access panel shows the time left as a line under the search field, and a click on the line clears the copy at once. "Clear now" in the bar at the bottom does the same, and is there for as long as the clipboard holds a copy of FerrisPass's, also one that is never cleared by the timer. For both FerrisPass asks macOS, once a second and whenever the panel is drawn, whether the clipboard has changed, by its change count alone; it reads neither the contents nor the types. The menu bar item asks the same question once a second as long as FerrisPass's own copy is on the clipboard, also when that copy is never cleared: its icon shows that the copy is there and how much of its time is left, and its menu has a command that clears it at once.

While the quick access panel is locked, secure event input is on for as long as the panel has keyboard focus, from the moment it gets it and before you type anything, so other programs do not see even the first keystroke. What you type there is held masked in memory, also while the Touch ID dialog has keyboard focus: secure event input is off for that time and the panel takes no keystrokes, and it is on again as soon as the panel has focus back. The text is wiped 30 seconds after the first keystroke, or as soon as FerrisPass runs again if the Mac slept through that moment, also while the Touch ID dialog is up, when you cancel, and when it looks like a password rather than a search (several words, no match). Only if it is still there once Touch ID has unlocked the vault does it become the panel's search; otherwise the search starts empty. It is never written to disk, to the log or to the list of recently used entries.

The Mac idle rule changes what holds off the auto-lock. With it chosen, any input macOS sees in your login session counts, in any app, and so does input that a program posts as if it were typed or moved: FerrisPass's own Auto-Type, a presentation remote, remote-control software, or a tool that nudges the mouse to keep the Mac awake. While one of those runs, the Mac never looks idle and the vault stays open until you lock it, the Mac sleeps or the screen locks. If that is not what you want, keep the default, which counts only input you give FerrisPass. Going back to 0.9.2 drops the Mac idle setting, because 0.9.2 rewrites `settings.json` with only the fields it knows, so with the FerrisPass auto-lock at Never there is then no idle lock until you choose the Mac idle time again; sleep and the lock screen still lock the vault at once.

## Supported versions

We patch the **latest minor release line only**. As of 2026-09, that's `0.9.x`. Older versions don't receive security updates. Auto-update is on by default and checks once per launch, so how quickly a user lands on a patched version depends on how often they start the app.

## Cryptographic summary

For transparency about the trust assumptions:

| Surface | Algorithm | Key location |
|---|---|---|
| Vault file encryption | whatever the .kdbx header specifies; a vault FerrisPass writes keeps the cipher the file already had. New KeePassXC and KeePass2 files are AES-256 | derived from the master password by the KDF below |
| Master-password KDF | whatever the .kdbx header specifies: Argon2d, Argon2id, or the older AES-KDF that KDBX 3 files carry | parameters come from the file, so they are as strong as the client that wrote it. `keepass::limits` refuses a header asking for more memory than we will allocate, but nothing raises a weak one. If the copy in the cloud asks for more work than FerrisPass accepts on its own, the sync rests until you have allowed it; the vault on this Mac then gets the same settings. Weaker ones never come in with a sync. A vault made by `keepass::create` starts with Argon2id, 64 MiB, 100 passes and 4 lanes, about a second on an M3 Pro |
| OAuth refresh tokens | none - opaque strings stored as-is | macOS Keychain, service `ferrispass-sync`, under the id of the Microsoft account. Under its address as long as a vault does not know the id, and what 0.9.6 has left there |
| Update bundle signing | minisign Ed25519 | public key embedded in binary at compile time, private key under maintainer custody |
| Update bundle delivery | TLS via `reqwest` (rustls) | system root CAs |
| Binary signing | Apple Developer ID + notarization | Apple PKI |

The two signatures cover different things and different routes. A DMG downloaded from the website carries the Apple signature and notarization, which is what Gatekeeper checks on first launch; it carries no minisign signature.

An update the running app installs is the other way round: the archive's minisign signature is checked before anything is unpacked, and the staged bundle is then checked for shape, not for an Apple signature. Gatekeeper checks the replacement on the next launch, so a bundle that is not properly signed fails then rather than at install time. Verifying it at install time is in the backlog.

The signed manifest also carries what FerrisPass says about the last versions, and whether one of them closes a security hole. Only the manifest can make an update a "security update"; the release notes cannot. These words are text on a page and nothing else: the app takes no address, no command and no picture from them, leaves out what is too long or has invisible characters in it, and installs the update the same way whatever they say.

So an attacker needs the minisign key to push an update the app installs, and Apple's signing infrastructure to get past Gatekeeper afterwards. Neither key alone gets a malicious build both installed and running.

## Unsafe code

The crate denies `unsafe_code`. The places below opt in, each for a system API that our dependencies offer no safe way to call. `tests/architecture.rs` keeps the same list and fails the build when an opt-in appears or disappears without it. New `unsafe` code goes only into its own module under `src/platform/`, with the reason in the module header.

| Where | Why |
|---|---|
| `src/platform/secure_input.rs` | Carbon secure event input around the fields for a master password; a guard that releases on blur, window deactivation, lock, quit and panic |
| `src/biometric/macos.rs` | the LocalAuthentication bindings mark ordinary calls `unsafe`: creating the context, `evaluatePolicy` for the Touch ID prompt, and reading the error in its reply |
| `src/session_lock.rs` | an Objective-C observer for the screen lock, sleep and user switch notifications, so the vault locks when the Mac does |
| `src/update/macos_installer.rs` | `renamex_np` with `RENAME_SWAP`, which swaps the old and the new app bundle in one step, so an interrupted update never leaves the user with neither |
| `src/launch/tempfile.rs`, `process_uid` | `getuid`, to check that the folder for launch payloads belongs to the current user |
| `src/keepass/document.rs`, `publish_new_no_clobber` | `renamex_np` with `RENAME_EXCL`, which puts a new vault file, or a file saved out of an entry, in place without replacing a file that appeared in the meantime |
| `src/keepass/document.rs`, `macos_full_sync` | `fcntl` with `F_FULLFSYNC`, so a saved vault is on the disk and not only in the drive's cache |
| `src/sync/icloud.rs`, `platform` | resolving a stored bookmark and using the URL `NSFileCoordinator` hands to its block, for vaults in iCloud Drive; the bindings mark both `unsafe` |
| `src/platform/front_window.rs` | for Auto-Type: Accessibility calls that read the title of the window in front and ask which app has the keyboard, each with a time limit, and one CoreGraphics call that tells whether an app has a window on the screen at all; what they return is checked for its type before it is used. See [Auto-Type and window titles](#auto-type-and-window-titles) |
| `src/platform/system_idle.rs` | one CoreGraphics call that reads the seconds since the last input in the login session, for the auto-lock alternative |
| `src/platform/secret_fd.rs` | for `ferrispass-cli run --secret-fd`: `fcntl` with `F_GETFD`, which only reads a descriptor's flags, to check before anything is unlocked that the one the master password was read from is open; `fcntl` with `F_DUPFD_CLOEXEC`, which moves the read end of each secret's pipe above the descriptors the program gets, and, between fork and exec, `dup2` and `close`, which put it on the descriptor the program reads and close the one the master password was read from; and, while the program runs, a signal handler, set and removed with `sigaction`, that passes SIGINT and SIGTERM on with `kill` |
| `src/platform/keyboard.rs` | Carbon calls that read what a key types on the keyboard layout in use and which shortcuts macOS has switched on, so the shortcut fields in the settings can refuse one that types a character. They read when a field asks, and change and register nothing |
| `src/platform/login_item.rs` | the login item: messages to `SMAppService` that ask for its state, register it, remove it and open System Settings, and one to the Apple event of the launch that says whether a login opened FerrisPass. Our bindings cover neither. It registers only when you turn on "Open at login" in the settings, or leave the last page of the first start with that switch on. The page shows it, and it is on until you turn it off |
| `src/platform/status_item.rs` | the menu bar item declares and initializes an Objective-C click target and sets the target and action for the button and each menu row. AppKit cannot check that the target answers the selector. It also sets the button's accessibility value, which AppKit takes as an object of any class |
| `src/platform/paper.rs` | the emergency sheet: CoreGraphics and CoreText calls that make a PDF in memory, measure text and draw it, and the AppKit call that opens the print dialog over a window, with an Objective-C object that hears whether something was printed. The bindings mark C calls `unsafe`. The sheet has an empty field for the password and never the password itself |
| `src/platform/save_panel.rs` | the panel that asks where to save a file of an entry: the one AppKit call that closes it when a lock comes. The binding marks it `unsafe` because it takes any object for its sender, and it gets none |

## Damaged and hostile vault files

Anybody who can write to the place where a vault is stored can replace the file, and anybody who knows the password of a shared vault can put anything into it. FerrisPass may refuse such a file, but it must not quit, hang or run out of memory over it:

- A file of more than 250 MB is not read. A header that asks for more than 1 GiB of memory for the key, or for hours of work, is refused before the work starts. If its Argon2 settings take more than a few seconds, you are asked first.
- A file may unpack to 512 MB more than its own size. The entries, groups, fields and tags in it may need about 768 MB of memory, which is enough for 130 MB of text besides attachments and earlier versions. A vault with more than that is not opened, and the message says that it is too large, not that it is damaged. The same limits apply before saving, so a vault that was saved can be opened again.
- Groups can be nested 126 deep, as in KeePass. If a sync or a restored group would go deeper, the groups that are too deep go to the top of the vault, or stay in the Trash if they are in there.
- A time that is cut off or outside the years 1 to 9999 becomes the nearest one that KeePass can hold, and is saved like that with the next change. An entry or group with an id that is there twice gets a new one.
- A one-time code link with impossible numbers gives no code. An icon that breaks the rules above is not drawn, and the entry shows its letter. Both stay in the file as they are.
- Passwords are encrypted one after the other over the whole file. All of them are decrypted before anything in the file is left out, so that one part nobody can use does not change the passwords after it.
- What cannot be read at all gives an error that says the file is damaged, and the file is not changed. The error quotes nothing from inside the file, also not on the command line or in a message about a sync.
- Of a very long text the search, the kind of an entry and quick access look at the first 10,000 bytes, and a list shows less than that. The whole text is still there and is what a copy takes. All tags of an entry together count as one text there, and a tag that does not fit is left out. A sign-in to SAP GUI reads the same as the row and the question before a production system. If a field it depends on is longer than that, there is no sign-in, and the main window names the field. An entry with more than 1,000 tags, extra fields or files, with more than 1 MB of text or with files of more than 1 GB together cannot be edited in the window, and one with such files cannot be duplicated either. A file that has several names in the entry counts once for each of them. The main window shows the first 1,000 extra fields and says that there are more, and it hides a value of more than 100,000 bytes and an address of more than 10,000 like a password, because only the whole of it says that it is no secret.

A test in the repository (`src/keepass/damaged_files.rs`) changes vaults at random, seals them again and opens, merges, edits and saves them, and builds quick access and the page "Security" from them. Another one (`src/ui/windows/main/tests/damaged.rs`) goes through such vaults in the main window: every place, the lists, what is hidden, the menus and the search. The first one also checks that every value that was not changed is still the same.

What this does not cover: a file that is made for it can still be slow to open, to merge or to scroll through. And FerrisPass cannot tell who changed a vault. Somebody with the password can change or delete entries like you can.

## Master-password handling - what FerrisPass does and doesn't do

| | |
|---|---|
| Password held in memory while vault is unlocked | its SHA-256, which is what KDBX uses; the password itself is dropped at unlock, before the key is derived. If you ticked "Enable Touch ID", one copy is kept until the vault is open or a lock comes. If you change the master password of a vault with Touch ID, one copy of the new one is kept until it is in the file and in the login keychain or a lock comes |
| Passwords typed in the new settings window | to turn on Touch ID or to change the master password. They stay in their fields until the step is done or folded away. Escape, another page, using another row, a lock, minimizing and closing the window empty the fields, and a lock that asks about an entry that is not saved does so before the answer. Behind another window they stay, since that may be where you look the password up, and what was made visible is covered. The fields are those of the unlock screen: what they held is freed and not wiped. A new master password is judged once when it is sent, and the copies `zxcvbn` makes for that are freed and not wiped either |
| Password of a vault that is being made in the first start | the five words that were rolled, those rolled before, an own password and what was typed to repeat it stay in memory until the page with the emergency sheet is left, because that page can show the password once more to copy it down. Then they are wiped. A lock, closing the window, quitting and a change of the master password in the settings wipe them earlier. The same holds for one more vault that is made in front of the main window. A lock that asks about an entry that is not saved wipes them without waiting for the answer. The page that shows them draws copies, the field an own password is typed into has some, and so does the accessibility tree, that one only while a password is shown and VoiceOver runs. An own password is judged while it is typed, and `zxcvbn` makes copies for that. All these are freed and not wiped. The field is emptied when its page goes, and the one for typing the password again as soon as it was right |
| Sign-in while joining a shared vault | its token is in memory while the pages for it are open. A lock and closing them end it, also while somebody is still in the browser. A vault that is joined while others are open gets its token from the keychain when it is unlocked, not from these pages. A pasted link goes to Microsoft Graph as text; FerrisPass never opens an address from it |
| Signing in again for a vault | takes only the account the vault has synced with before, and needs nothing from inside the vault. So a lock does not end it, also while somebody is still in the browser. Closing its window does, until somebody has signed in. Then the sign-in goes into the login keychain, and the token stays in memory only for vaults that are open |
| What an error of the sync says | the status, what Microsoft calls the error and, from its sign-in, the first line of the explanation. That line can name your account. A word longer than 64 characters is left out, because a token is one. An answer that cannot be read is not quoted, and no address of a transfer is named |
| A new copy in OneDrive | FerrisPass sends the vault file as it is on disk, encrypted, and never replaces a file with it. It goes to an address that Microsoft gives out for this one file and that works without a sign-in for whoever has it. It is only in memory, and no error names it or the address behind a download |
| Password persisted to disk | **never** |
| Password sent over the network | **never** - the cloud provider only sees ciphertext |
| Password stored in Keychain | **only if you enable Touch ID for that vault** - see below |
| Auto-lock timeout | configurable in Settings; default 4 minutes without input in a FerrisPass window, the quick access panel, the global shortcuts or the menu bar item. Input in other apps does not count, unless you choose to lock after the Mac itself has been idle for 5, 15 or 30 minutes instead; then input in any app counts. It locks an open vault, and it wipes the words of a new one and a master password that are on the pages of the first start or typed on the unlock screen, also when no vault is open |
| Clipboard auto-clear after copy | for what you copy with FerrisPass's own copy actions: configurable, default 10 seconds; also at quit and at launch (at launch only with "Paste from Other Apps" set to Always Allow). A one-time code goes when it ends at the latest, also with the timer at Never. Text you copy or cut out of an editor field with the standard editing commands is an ordinary copy and is not cleared |

### Touch ID and the login keychain

Enabling Touch ID for a vault writes that vault's master password into your
**login keychain**, under the service `ferrispass-biometric`. This is what
makes an unlock without typing possible at all.

What that means, precisely:

- The Touch ID prompt runs inside FerrisPass. It gates *our* read of the item,
  not the item itself. macOS guards the item with the login keychain's own
  access control.
- Another program running as you can therefore ask macOS for it. On a standard
  setup macOS shows an "allow" dialog for a program that is not FerrisPass, and
  you can deny it; it is not a silent read for an arbitrary process, but it is
  also not gated on your fingerprint.
- We would rather bind the item to FerrisPass's code signature with a
  `SecAccess` list. The `security-framework` crate exposes no safe way to do
  that for a generic password item, and doing it by hand means Core Foundation
  FFI around the most sensitive secret in the app. That is a change worth
  making on its own, with its own review, and it has not been made yet.
- Turning the feature off, or choosing "Forget Touch ID" on the unlock screen,
  removes the item. If macOS does not delete it, FerrisPass says so, and Touch
  ID stays on. A vault without Touch ID enabled never has its password in the
  keychain.
- When the first vault gets Touch ID, the Mac password does not work in its
  place until you allow that in the settings. A further vault leaves your
  setting as it is.
- Changing the master password replaces what the item holds. If macOS refuses
  that, FerrisPass deletes the item, and Touch ID is off.
- A new master password does not reach the copies that exist already. Backups,
  earlier versions in a cloud and files somebody has copied still open with the
  old one.

The switch on the unlock screen says this in one line where you decide.

### Auto-Type and window titles

Auto-Type is off until you turn it on. It needs one macOS permission,
Accessibility, and uses it for three things: sending the keystrokes, reading
the title of the window in front when an attempt starts, and asking which app
has the keyboard before it types. FerrisPass does not use Screen Recording and
never asks for it. The title is compared in memory, may be shown in a
notification, and is not stored or logged.

What the hotkey (⌃⌥⌘V by default) may type:

- An entry is picked only by a window association set on it (in KeePassXC or
  KeePass), or by an app whose name is exactly the host in the entry's URL. A
  window title alone never picks an entry, in any app. A window without a title
  that FerrisPass can read matches no association, not even `*`.
- In a browser nothing is picked, not even by an association that matches.
  KeePass and KeePassXC do type there. A page chooses its own title and can
  copy any other, so the title does not tell which site gets the password.
  Check the address yourself, select the entry in FerrisPass and press ⌘⇧T.
- If more than one entry matches, nothing is typed.
- Nothing goes into a panel on top of the window. A panel can take the keyboard
  and leave the app behind it in front, as Spotlight does, and the entry was
  picked for that app.

With ⌘⇧T you select the entry and have three seconds to click the place where it
shall go. FerrisPass types into whatever has the keyboard then, also into a
panel, for example the login window of an app in the menu bar.

FerrisPass never types into itself. Before each step of the sequence it checks
that the same running app is still in front and that the keyboard has not moved
to another app, and stops if it has. If a panel closes on the way, the app
behind it does not get the rest. The username is one step and the password is
another.

What counts as a browser: every app that macOS lists as able to open https
addresses, any copy of it, the web apps that such a browser saved to the Dock,
every app that names http or https addresses in its own `Info.plist`, and a list
of known browsers. If macOS gives no list, every app counts. Some of these apps
are more than a browser, for example a terminal that can show web pages, a video
player or a program for virtual machines. Associations are not used in them
either.

What this does not cover:

- A window title is not an identity in other apps either. Every app chooses its
  own, and a program or a server you are connected to can set the title of a
  terminal window. An association says "type this password into any window with
  a title like this".
- An app that shows web pages in a window of its own, such as a sign-in window
  or a mail, and is not registered for https addresses, counts as an ordinary
  app. The page may set the title there.
- macOS cannot always say which app has the keyboard, for example when that app
  does not answer within half a second. FerrisPass then goes by the app in front,
  and a panel on top of it goes unnoticed.
- With ⌘⇧T you choose the entry and the place, and FerrisPass types without
  checking the page.
- The check between the steps compares the app, not the window or the browser
  tab, because sign-in pages change their title on the way. If you switch the
  tab while FerrisPass types, the rest goes into the new tab.

Nothing is typed without you pressing a key: a page or an app cannot start
Auto-Type by changing its title.
