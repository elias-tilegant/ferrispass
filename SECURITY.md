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

Out of scope (will be acknowledged but won't be patched as security issues):

- Risks from a compromised host OS - we trust macOS to be honest about which app is asking for Keychain items
- Hardware key-loggers, screen recorders, evil-maid attacks on a laptop the attacker has physical access to
- Memory-dump attacks on a running unlocked vault - the decrypted entries and the composite key are unavoidably in process memory while you're using the app. The master password itself is not: it is reduced to its SHA-256 at unlock, which is the only form KDBX uses. That hash still opens this vault, so the gain is narrow and worth stating plainly: what a dump does not yield is the password itself, which is the thing people reuse elsewhere. The exception is the login keychain when you enable Touch ID
- Brute-force against weak master passwords - this is a user-side issue, not a FerrisPass bug
- Denial of service against the update endpoint (GitHub's problem)

## Supported versions

We patch the **latest minor release line only**. As of 2026-09, that's `0.9.x`. Older versions don't receive security updates. Auto-update is on by default and checks once per launch, so how quickly a user lands on a patched version depends on how often they start the app.

## Cryptographic summary

For transparency about the trust assumptions:

| Surface | Algorithm | Key location |
|---|---|---|
| Vault file encryption | whatever the .kdbx header specifies; a vault FerrisPass writes keeps the cipher the file already had. New KeePassXC and KeePass2 files are AES-256 | derived from the master password by the KDF below |
| Master-password KDF | whatever the .kdbx header specifies: Argon2d, Argon2id, or the older AES-KDF that KDBX 3 files carry | parameters come from the file, so they are as strong as the client that wrote it. `keepass::limits` refuses a header asking for more memory than we will allocate, but nothing raises a weak one |
| OAuth refresh tokens | none - opaque strings stored as-is | macOS Keychain or Windows Credential Manager, service `ferrispass-sync` |
| Update bundle signing | minisign Ed25519 | public key embedded in binary at compile time, private key under maintainer custody |
| Update bundle delivery | TLS via `reqwest` (rustls) | system root CAs |
| Binary signing | Apple Developer ID + notarization | Apple PKI |

The two signatures cover different things and different routes. A DMG downloaded from the website carries the Apple signature and notarization, which is what Gatekeeper checks on first launch; it carries no minisign signature.

An update the running app installs is the other way round: the archive's minisign signature is checked before anything is unpacked, and the staged bundle is then checked for shape, not for an Apple signature. Gatekeeper checks the replacement on the next launch, so a bundle that is not properly signed fails then rather than at install time. Verifying it at install time is in the backlog.

So an attacker needs the minisign key to push an update the app installs, and Apple's signing infrastructure to get past Gatekeeper afterwards. Neither key alone gets a malicious build both installed and running.

## Damaged and hostile vault files

Anybody who can write to the place where a vault is stored can replace the file, and anybody who knows the password of a shared vault can put anything into it. FerrisPass may refuse such a file, but it must not quit, hang or run out of memory over it:

- A file of more than 250 MB is not read. A header that asks for more than 1 GiB of memory for the key, or for hours of work, is refused before the work starts. If its Argon2 settings take more than a few seconds, you are asked first.
- A file may unpack to 512 MB more than its own size. The entries, groups, fields and tags in it may need about 768 MB of memory, which is enough for 130 MB of text besides attachments and earlier versions. A vault with more than that is not opened, and the message says that it is too large, not that it is damaged. The same limits apply before saving, so a vault that was saved can be opened again.
- Groups can be nested 126 deep, as in KeePass. If a sync or a restored group would go deeper, the groups that are too deep go to the top of the vault, or stay in the Trash if they are in there.
- A time that is cut off or outside the years 1 to 9999 becomes the nearest one that KeePass can hold, and is saved like that with the next change. An entry or group with an id that is there twice gets a new one.
- A one-time code link with impossible numbers gives no code. An icon that is broken or larger than 4096 pixels on a side is not drawn, and the entry shows its letter. Of an icon that moves, only the first frame is shown. All of them stay in the file as they are.
- Passwords are encrypted one after the other over the whole file. All of them are decrypted before anything in the file is left out, so that one part nobody can use does not change the passwords after it.
- What cannot be read at all gives an error that says the file is damaged, and the file is not changed.

A test in the repository (`src/keepass/damaged_files.rs`) changes vaults at random, seals them again and opens, merges and saves them. It also checks that every value that was not changed is still the same.

What this does not cover: a file that is made for it can still be slow to open, to merge or to scroll through. And FerrisPass cannot tell who changed a vault. Somebody with the password can change or delete entries like you can.

## Master-password handling - what FerrisPass does and doesn't do

| | |
|---|---|
| Password held in memory while vault is unlocked | its SHA-256, which is what KDBX uses; the password itself is dropped at unlock |
| Password persisted to disk | **never** |
| Password sent over the network | **never** - the cloud provider only sees ciphertext |
| Password stored in Keychain | **only if you enable Touch ID for that vault** - see below |
| Auto-lock timeout | configurable in Settings; default 4 minutes idle |
| Clipboard auto-clear after copy | configurable; default 10 seconds |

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
  removes the item. A vault without Touch ID enabled never has its password in
  the keychain.

The enrolment checkbox says this in one line where you decide.

### Auto-Type and window titles

Auto-Type is off until you turn it on. On macOS it needs one permission,
Accessibility, and uses it for three things: sending the keystrokes, reading
the title of the window in front when an attempt starts, and asking which app
has the keyboard before it types. FerrisPass does not use Screen Recording and
never asks for it. On Windows the same three come from `GetForegroundWindow`,
`GetWindowTextW` and the foreground process path, with no permission prompt.
The title is compared in memory, may be shown in a notification, and is not
stored or logged.

What the hotkey (⌃⌥⌘V by default on macOS, Ctrl+Alt+V on Windows) may type:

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

What counts as a browser: on macOS every app that macOS lists as able to open
https addresses, any copy of it, the web apps that such a browser saved to the
Dock, every app that names http or https addresses in its own `Info.plist`, and
a list of known browsers. If macOS gives no list, every app counts. On Windows
the executable name from the foreground process path is compared with the same
known-browser list. Some of these apps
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
