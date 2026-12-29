# FerrisPass

A password manager for the Mac. Your passwords are in one encrypted file, the vault, and you decide where it is kept.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/readme/main-dark.webp">
  <img src="docs/img/readme/main-light.webp" alt="The main window: folders on the left, the entries in the middle, the entry of a city library on the right. Ferris the crab sits on top of the window.">
</picture>

The vault is an ordinary KeePass file (`.kdbx`). KeePassXC opens it on Windows and Linux, and there are apps for iPhone and Android that open it too. FerrisPass needs no account and has no server. It is free, and it speaks English and German.

## Install

Download the `.dmg` from the [latest release](https://github.com/elias-tilegant/ferrispass/releases/latest), open it and drag FerrisPass into Applications. You need a Mac with Apple silicon and macOS 26 or later. The app is signed, and Apple has scanned it for malware (notarized), so macOS opens it without a warning.

When you first open FerrisPass, you make a new vault or open one you already have. If your passwords are in another manager or in the browser, export them there, import the export in [KeePassXC](https://keepassxc.org/) and open the file it saves. Delete the export afterwards: it holds all your passwords unencrypted.

## What it is like to use

Press ⌃⌥⌘P (Control, Option, Command and P) in any app and type a few letters. Copy the user name, the password or a one-time code, and carry on. The clipboard is cleared after ten seconds.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/readme/quick-access-dark.webp">
  <img src="docs/img/readme/quick-access-light.webp" width="720" alt="Quick Access: a search for lib has found the entry of the city library">
</picture>

- **Logins, cards, Wi-Fi, notes and servers** each have the fields they need, and you can add your own. There are folders, tags, favorites and attached files.
- **Touch ID** unlocks a vault once you have turned it on for that vault.
- **Two Macs or several people** can use one vault through iCloud Drive, OneDrive or SharePoint. If the same password was changed in two places, FerrisPass shows you both and asks which one counts.
- **Mistakes** can be undone: ⌘Z brings back what you deleted, there is a trash, and every entry keeps its earlier versions.
- **The Security page** lists passwords that are expired, reused or easy to guess, and what to change when somebody leaves a shared vault.
- **An emergency sheet** to print has room for the master password. Nobody can reset it if you forget it.
- **For scripts** there is a [command line tool](docs/cli.md).

You can use FerrisPass from the [keyboard](docs/shortcuts.md) and with VoiceOver.

## What it does not do

- Fill in passwords in your browser automatically. You copy them, or FerrisPass types them into the field you click.
- Use passkeys, or hardware keys such as a YubiKey.
- Import from other password managers.
- Run on Windows, Linux or a phone.
- Save files in the old KDBX 3 format. It opens them read-only, and KeePassXC can convert them.

There is also no SSH agent and no check against lists of stolen passwords.

If you need any of this, [KeePassXC](https://keepassxc.org/), [KeePassium](https://keepassium.com/) and [Strongbox](https://strongboxsafe.com/) work with the same kind of file.

## Is it safe?

The vault is encrypted on your Mac, and the cloud only ever gets the encrypted file. FerrisPass sends no statistics and no crash reports. It asks GitHub for updates each time it starts, which you can turn off. If you have it fetch website icons, DuckDuckGo learns which websites are in your vault. If you use FerrisPass to sign in to SAP GUI, it writes the SAP password to a file that only your macOS account can read, and deletes that file after 30 seconds.

No security company has audited it. [SECURITY.md](SECURITY.md) says what FerrisPass protects, what it cannot protect against, and how to report a vulnerability in private.

## Guides

- [A vault in iCloud Drive](docs/getting-started-icloud.md)
- [A vault in SharePoint or OneDrive](docs/getting-started-sharepoint.md), including one that somebody has sent you a link to
- [Keyboard shortcuts](docs/shortcuts.md)
- [Command line](docs/cli.md)
- [What is new](https://github.com/elias-tilegant/ferrispass/releases)

If something does not work, [open an issue](https://github.com/elias-tilegant/ferrispass/issues/new).

## How it is made

FerrisPass is written in Rust with [GPUI](https://github.com/zed-industries/gpui), the framework behind the Zed editor.

It is my own project. I used to run KeePass 2 in a Windows virtual machine, because of its OneDriveSync plugin. Then more and more of us at work had a Mac, and that stopped being a real option. So I built a KeePass app for the Mac that syncs with OneDrive itself.

I also used to write my code by hand. Today AI writes most of it, and that lets one person build much more. I am the architect: I decide what gets built, how the parts fit together and when something is good enough, and I am responsible for the result.

Rust helps, because its compiler rejects whole classes of mistakes before anything runs. It does not catch wrong logic. So a second AI model reviews every change, and more than 6,000 automated tests have to pass. AI wrote most of those as well. Then I try the app on my Mac. GitHub builds each release from the public code.

If you want to look inside or change something, start with [CONTRIBUTING.md](CONTRIBUTING.md) and the [architecture](docs/architecture.md).

## License

[GPL-3.0-or-later](LICENSE). If you pass on a changed version, you have to publish your changes under the same license.

[Elias Tilegant](https://github.com/elias-tilegant)
