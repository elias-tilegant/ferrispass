# Security policy

FerrisPass is a password manager for macOS. It holds passwords, the keys behind one-time codes and sign-ins to Microsoft. If you find a way to get at them, please report it as described here.

## Reporting a vulnerability

Please don't open a public issue for a security problem. Anyone could exploit it until a fix is out.

Use GitHub's private vulnerability reporting:

1. Go to https://github.com/elias-tilegant/ferrispass/security/advisories/new
2. Describe the issue, ideally with a minimal reproduction.

I aim to answer within 72 hours and to fix a high-severity issue within 14 days.

## What counts as a vulnerability

- A build that breaks a promise of the [security contract](docs/security-contract.md).
- Mistakes in decrypting or encrypting a vault: KDBX 4 parsed wrongly, weak parameters for the key derivation, plaintext on the disk. The [file that signs you in to SAP GUI](docs/security-contract.md#the-launch-file) is the one place where FerrisPass writes a password to the disk on purpose.
- A crafted vault file, website icon address or SharePoint response that can read secrets out of the running app.
- A [damaged or crafted vault file](docs/security-contract.md#damaged-and-hostile-vault-files), .kdbx or .kdb, that makes FerrisPass quit, hang or run out of memory.
- A Microsoft refresh token that leaks out of the macOS Keychain, or an access token kept beyond its lifetime.
- A way around the signature check of updates, a downgrade, or a replayed update manifest.
- A way into the build through a pinned dependency, the `keepass-rs` fork in particular, or through the release pipeline on GitHub Actions.
- Wrong access rights in the keychain that let other apps read what FerrisPass keeps there.
- A secret that one of [FerrisPass's own copy actions](docs/security-contract.md#the-clipboard) puts on the clipboard without its marks (concealed, transient, this Mac only), or that stays there after the timer, a lock, quit or launch. The contract says when FerrisPass checks at launch.
- A secret from `ferrispass-cli run --secret-fd` that FerrisPass also puts into the program's arguments or environment, a file, a log line or an error message. The same goes for a Touch ID prompt of `run` with more text from the command line than [the contract allows](docs/security-contract.md#the-command-line).

These get an answer, but no security fix:

- A compromised macOS. FerrisPass relies on it to say truthfully which app asks for a keychain item.
- Hardware keyloggers, screen recorders, and somebody who tampers with a Mac they have in their hands.
- Reading the memory of FerrisPass while a vault is unlocked, or locked with changes that are not saved yet.
- Guessing a weak master password.
- Denial of service against the address FerrisPass gets its updates from, which is GitHub's.

## Supported versions

Only the latest minor release line gets security updates. With 1.0.0 out, that is `1.0.x`.

FerrisPass checks for an update each time it starts, unless you have turned that off. How soon you hear about a fix depends on how often you start the app.

## What FerrisPass protects

Your vault is one encrypted KDBX file. If you sync it, iCloud Drive, OneDrive or SharePoint gets only that encrypted file. The master password never goes over the network.

FerrisPass needs the master password once, to unlock. Once the vault is open, it keeps only the SHA-256 of it, the form KDBX works with. It does not store the password itself anywhere, unless you turn on Touch ID. While you type it, macOS keeps the keystrokes from other programs. If macOS refuses that, the window says so.

FerrisPass locks when you have not used it for 4 minutes. You can change the time or turn this off. While an entry has changes you have not saved, work in other apps counts as use too, for up to an hour after your last input in FerrisPass, and all open vaults stay open that long. If FerrisPass locks after all, what you typed waits in memory, encrypted, and is in the editor again once you unlock. It is lost if you quit FerrisPass, and in a few rare cases ([all of them](docs/security-contract.md#an-entry-you-have-not-saved)). FerrisPass also locks when the Mac sleeps or its screen locks. A lock closes every vault. If the last changes of a vault are not in its file yet, the vault stays decrypted in memory until they are saved or you discard them. It opens again only with the password and key file it had when it was locked, typed or through Touch ID.

What you copy with FerrisPass's own copy actions is cleared after 10 seconds by default, and when FerrisPass locks or quits. Text you select in a field and copy yourself is an ordinary copy and stays.

Before a save replaces the vault file, FerrisPass checks whether another program has changed it. If so, it merges both sides first, or leaves the file alone if that does not work. The app installs an update only if its signature matches the key built into the app.

Some things you do take data out of the vault unencrypted, such as copying, typing or saving an attached file. If you fetch website icons, DuckDuckGo gets the host names of the entries without an icon. If you sign in to SAP GUI, FerrisPass writes the password of that entry to a file that only your macOS account can read. It deletes the file after 30 seconds by default, and when it locks or quits.

## What it cannot protect against

- Malware on your Mac. While a vault is unlocked, or locked with changes that are not saved yet, its entries and the key are in the memory of FerrisPass. Anyone who can read that memory has them. FerrisPass does not keep the master password itself there, but its SHA-256 opens this vault too, and leftovers of what you typed can remain until that memory is used again.
- Programs that ask for the Touch ID item. With Touch ID, the master password is in your login keychain. The fingerprint guards the moment FerrisPass reads it, and not the item itself. If another program asks for it, macOS shows a dialog on a standard setup. If you allow it, that program gets the password without your fingerprint. The contract has [the details](docs/security-contract.md#touch-id-and-the-login-keychain).
- A weak master password. Anyone who has the file can guess for as long as they like.
- Old copies. After you change the master password, backups and earlier versions in a cloud still open with the old one.
- People you share a vault with. Anyone who knows its password can read, change and delete everything in it, and FerrisPass cannot tell who did.
- Other apps that read the clipboard before it is cleared. The marks on a copy ask clipboard managers not to keep it, but macOS does not enforce that.
- A window that lies about its title. FerrisPass can type a login into another app, and one shortcut finds the entry by the title of the window, which every app chooses itself. That shortcut is off until you turn it on, and it finds nothing in a browser. [Typing in and window titles](docs/security-contract.md#typing-in-and-window-titles) has the rules and their gaps.

## No independent audit

Nobody outside the project has audited FerrisPass. The code is public, and so is the list of places that use [`unsafe` Rust](docs/security-contract.md#unsafe-code), so you can check it yourself.

## Security contract

The exact promises, with every condition and exception, are in the [security contract](docs/security-contract.md). It also has the [cryptographic summary](docs/security-contract.md#cryptographic-summary). Where this page is shorter than the contract, the contract counts.
