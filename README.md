# FerrisPass

[![CI](https://github.com/elias-tilegant/ferrispass/actions/workflows/ci.yml/badge.svg)](https://github.com/elias-tilegant/ferrispass/actions/workflows/ci.yml)

A password manager for macOS that works with KeePass files, written in Rust on top of [GPUI](https://github.com/zed-industries/gpui).

Your passwords are in one encrypted file, a vault, that belongs to you. It is a KeePass file (`.kdbx`), so KeePassXC, KeePass and the KeePass apps for phones open it as well. FerrisPass has no account and no server of its own.

FerrisPass writes KDBX 4 and keeps the encryption settings a vault already has. It opens files in the older KDBX 3 format too, but only to read them; KeePassXC can convert them.

For scripts and local AI agents there is a command line tool, see the [FerrisPass CLI](docs/cli.md).

## What it does

**Vaults**

- Make a new vault, open one from KeePass or KeePassXC, or join a shared one with a link. A new vault gets a master password of five words or your own, and an emergency sheet to print.
- Have several vaults open at once and switch between them. The search says when another open vault has what you are looking for.
- Unlock with the master password, with a key file as well if the vault has one, or with Touch ID.

**Entries**

- Logins, SAP systems, servers, remote access, notes, cards and Wi-Fi networks, each with the fields it needs, and fields of your own.
- Folders, tags, favorites, files, and a trash. ⌘Z brings back an entry you have just deleted.
- One-time codes with the time they have left. In a code's last five seconds a copy waits for the next one.
- New passwords by a rule you choose: mixed characters, easy to type, words or digits only.
- Earlier versions of an entry: look at one and bring it back.
- The page "Security" lists passwords that are expired, reused or easy to guess. It asks nobody on the internet, so it does not know whether a password was stolen.

**Getting a password where it is needed**

- Quick Access: ⌃⌥⌘P, or the shortcut you choose, opens a search over the app in front of you. It copies a password or a code, opens the website or signs in to SAP GUI.
- Typing in: a shortcut (⌃⌥⌘V, or the one you choose) types the user name and the password into the sign-in window of an app. It is off until you turn it on in **Settings → Quick Access**. FerrisPass types only when exactly one entry fits the window in front: by the window title you have set for it in KeePassXC or KeePass, or because the host in the address of the entry is exactly the name of the app. In a browser it never picks an entry by itself, because a page chooses its own title. Check the address, select the entry and press ⇧⌘T. This needs the macOS permission "Accessibility", never Screen Recording. [SECURITY.md](./SECURITY.md#typing-in-and-window-titles) has the details.
- An icon in the menu bar shows whether a vault is open and whether something you copied is still on the clipboard.

**Locking and copying**

- FerrisPass locks after four minutes without input in FerrisPass, or after the time you choose, and at once when the screen of the Mac locks, when the Mac sleeps and when you close the main window. You can switch off that closing the window locks.
- What you copy is cleared after ten seconds, or after the time you choose, and when FerrisPass locks.

**Several Macs and several people**

- Sync through iCloud Drive, OneDrive or SharePoint. FerrisPass puts an encrypted copy in iCloud Drive or in your OneDrive and shows how another Mac gets to it. If two Macs changed the same vault, both sets of changes come together, and FerrisPass asks only where both changed the same thing. The same happens when another program changed the file. See [SharePoint](./docs/getting-started-sharepoint.md) and [iCloud Drive](./docs/getting-started-icloud.md).
- When somebody who had access to a shared vault leaves, a list of what to change, in the order that matters.

**Looks**

- Light, dark, or as macOS has it. Two text sizes, and a list with one line or two for each entry.
- English and German. FerrisPass speaks the language of your Mac.
- Every window can be used with the keyboard alone, and names its parts for VoiceOver.

## Installation

Download `FerrisPass-X.Y.Z-arm64.dmg` from the [Releases](https://github.com/elias-tilegant/ferrispass/releases) page, open it, drag `FerrisPass.app` into `Applications`.

The app is signed with a Developer ID and Apple-notarized, so first launch opens cleanly with no Gatekeeper override.

Requires Apple Silicon (M1 or newer) and macOS 26 or later. Intel Macs are not supported.

## Keyboard shortcuts

| In any app | |
|---|---|
| Quick Access | ⌃⌥⌘P, or the one you choose |
| Type user name and password into the window in front | ⌃⌥⌘V, or the one you choose; off by default |

| In the main window | |
|---|---|
| Search | ⌘F |
| Switch vault | ⌘O |
| What the entry is for: open the website, sign in | Return |
| Copy user name | ⌘C |
| Copy password | ⇧⌘C |
| Copy one-time code | ⌥⌘C |
| Copy address | ⇧⌘L |
| Show or hide the password | ⌘Y |
| Type into another window, after three seconds to click it | ⇧⌘T |
| New entry | ⌘N |
| Edit entry | ⌘E |
| Set or remove a favorite | ⌘D |
| Move to trash | ⌘⌫ |
| Undo the last deletion | ⌘Z |
| New folder | ⇧⌘N |
| Save | ⌘S |
| Sync now | ⌘R |
| Show or hide the sidebar | ⌃⌘S |
| Menu of an entry | ⌃Return |
| Lock everything | ⌘L |
| Close the window, which locks | ⌘W |
| Settings | ⌘, |
| Sync settings of the vault | ⇧⌘, |
| Light or dark | ⇧⌘D |
| Quit | ⌘Q |

On a card, ⌘C copies its number, ⇧⌘C its PIN and ⌥⌘C its security code. On a Wi-Fi network ⌘C copies the name. While you edit an entry, ⇧⌘C copies what is in the form, saved or not.

Closing the window leaves FerrisPass running in the Dock and the menu bar. A click on the icon in the Dock brings back the window with the lock screen.

## Updates

FerrisPass asks GitHub for a newer version once per launch. If there is one, a line in the sidebar of the main window and the settings under **General → Updates** say so. **Install** downloads it, checks its signature against a public key inside the app and puts it in the place of the old one. The app that is running stays the old one until it is started again, with **Restart** or by you. "What's new" says what a version changes, before and after the update.

Besides Apple's Developer ID and notarization, which are for the DMG, every update and its complete manifest carry [minisign](https://jedisct1.github.io/minisign/) signatures. The signed manifest binds the version, URL, payload size, and payload signature; all checks must pass before an update is applied.

To turn it off: **Settings → General → Updates → Check for updates at launch**. **Check now** works either way.

The auto-updater lives in `src/update/`; the public key it verifies against is `bundle/minisign-pub.txt`, embedded into every build at compile time via `include_str!`.

## Command-line interface

FerrisPass ships `ferrispass-cli` inside the signed app bundle. Register it
in the settings under **General → Terminal**, with **Install…**. macOS creates
`/usr/local/bin/ferrispass-cli` as a link to the bundled binary, so **Install** in
the app also updates the CLI, at once. **Remove…** in the same place takes it away again.

```sh
ferrispass-cli --vault ~/Documents/home.kdbx vault info
ferrispass-cli --vault ~/Documents/home.kdbx entry search github
```

The CLI prompts for the master password without echoing it. Enrolled vaults can
use Touch ID. In clamshell mode, explicitly allow the macOS account-password
fallback:

```sh
ferrispass-cli --touch-id --allow-device-passcode \
  --vault ~/Documents/home.kdbx vault info
```

Use `--format json` for scripts and agents. Secret fields are redacted unless a
specific entry, field and `--reveal` are requested, and `--reveal` prints only
on a terminal; scripts and agents get a secret through `run --secret-fd`, which
hands it to the program they start on a file descriptor. Mutations are dry runs
until `--commit` is supplied. See the [CLI guide](./docs/cli.md) for the complete
command overview, safe password input and the two-step sync flow.

## Security notes

- The master password is needed once, at unlock. What stays in memory is its SHA-256, the only form KDBX uses, and saving encrypts with it. Touch ID is the exception: turning it on for a vault puts the master password into your login keychain. [SECURITY.md](./SECURITY.md) says what that means.
- KDBX files are read and written by a [forked keepass-rs](https://github.com/elias-tilegant/keepass-rs). It has fixes for KDBX 4 without which KeePassXC does not open what was written, and a merge that knows files and icons. `Cargo.toml` names the exact revision.
- The sign-in to Microsoft is kept in the macOS keychain (service `ferrispass-sync`), one for each account. The token that comes from it is only in memory and lasts about an hour.
- The list of your vaults (`~/Library/Application Support/ferrispass/recent.json`) holds paths, no passwords and no tokens.

## Beside other programs

What is there and what is not, beside three other programs for KeePass files.

| Capability | FerrisPass | [KeePassXC](https://keepassxc.org/) | [KeePassium](https://keepassium.com/) | [Strongbox](https://strongboxsafe.com/) |
|---|---|---|---|---|
| Platform focus | macOS, Apple Silicon | Windows, macOS, Linux | iPhone, iPad, Mac | iPhone, iPad, Mac, Apple Watch |
| License / source model | GPL-3.0-or-later, open source | GPLv3, open source | GPLv3, open source | Open source, commercial Pro tier |
| KDBX read/write | Yes, KDBX 4; KDBX 3 to read | Yes | Yes, KDB/KDBX | Yes, plus Password Safe |
| Password generator | Yes | Yes | Yes | Yes |
| TOTP / one-time codes | Yes | Yes | Yes | Yes |
| Favorites / tags | Yes; a favorite is the tag `Favorite`, which KeePassXC shows too | Yes | Yes | Yes |
| Search and basic entry editing | Yes | Yes | Yes | Yes |
| Browser or OS AutoFill | Not yet | Browser extension | iOS/macOS AutoFill | iOS/macOS AutoFill and browser extensions |
| Typing into other apps (Auto-Type) | Yes, with a shortcut | Yes | Not a primary feature | Not a primary feature |
| Cloud sync | iCloud Drive, OneDrive, SharePoint | File-based / bring your own sync | Broad Files app and direct cloud support | Broad cloud, WebDAV, SFTP support |
| Conflict handling / merge | Both copies are merged, with every sync and when another program changed the file | KeeShare / database tools | Merge support | Advanced sync and merge |
| Passkeys | Not yet | Yes | Yes | Yes |
| Hardware keys | Not yet | YubiKey / OnlyKey challenge-response | YubiKey | YubiKey |
| Password auditing | Expired, reused and easy to guess; no check against leaks | Yes | Premium leak audit | Yes |
| SSH agent | Not yet | Yes | No | macOS Pro |
| In-app updates | Yes, signed GitHub Releases | Platform/package dependent | App Store | App Store |

## Development

Run `scripts/fetch-crates.sh` once after cloning the repository: it gets every crate the build needs, and after that a build needs no network.

For local development:

```sh
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
cargo run
```

Tested on macOS only. Linux builds, but the sync with OneDrive and SharePoint expects the Apple Keychain, and iCloud Drive is macOS-only by nature.

CPU-specific codegen speeds up Argon2 and AES noticeably, but it must not be
committed: a binary built with it crashes on any Mac older than the build
machine. Opt in locally by adding this to `~/.cargo/config.toml`:

```toml
[build]
rustflags = "-C target-cpu=native"
```

## Structure

```text
src/
  app/        application bootstrap, AppState, recents, settings, time helpers
  cli.rs      headless command tree, JSON contract and sync planning
  cli_install.rs  macOS CLI registration and removal
  domain/     UI-safe vault snapshot types, decrypted for display
  keepass/    keepass-rs adapter, document, password generator, two-file merge
  sync/       SharePoint device-code auth and Graph API, iCloud Drive adapter,
              sync service, keychain tokens
  ui/         the windows and what they are made of: design system, view models
examples/
  dump_xml.rs interop diagnostic - prints the decoded KDBX inner XML
```

## Building a release DMG

`scripts/build-mac.sh` produces a notarized, stapled, arm64 `.dmg` ready for distribution. Pipeline: fetch the crates → `cargo build --release --target aarch64-apple-darwin` without a network → `.app` bundle → `codesign --options runtime` → `create-dmg` → `notarytool submit --wait` → `stapler staple`.

```sh
scripts/build-mac.sh                  # full release build
scripts/build-mac.sh --skip-notarize  # local iteration, no Apple roundtrip
```

Requirements (one-time setup):
- Xcode Command Line Tools (`xcode-select --install`)
- `Developer ID Application` certificate in Keychain (Xcode → Settings → Accounts → Manage Certificates)
- Notarization credentials stored as Keychain profile named `ferrispass-notarize`:
  ```sh
  xcrun notarytool store-credentials "ferrispass-notarize" \
      --apple-id <your-apple-id> --team-id <your-team-id> \
      --password <app-specific-password>
  ```
- `bundle/icon/AppIcon.icon` - the app icon, an Icon Composer document. The script compiles it with `actool`, which needs full Xcode 26 or newer; the Command Line Tools alone have no `actool`
- Optional: `brew install create-dmg` (prettier DMG window; falls back to plain `hdiutil` if absent)

Forks must edit the `TEAM_ID`, `SIGNING_IDENTITY`, and `BUNDLE_ID` constants at the top of `scripts/build-mac.sh` to match their own Apple Developer account, plus generate their own minisign keypair (`scripts/setup-minisign.sh`) and update the `UPDATE_ENDPOINT` constant in `src/update/mod.rs` to point at their fork's release URL. The embedded public key is unique per fork - users of one fork won't accept update bundles signed by another.

### Automated releases (GitHub Actions)

`.github/workflows/release.yml` runs the full pipeline on every `v*` tag push and attaches the resulting DMG to a GitHub Release. Required repo secrets:

| Secret | Source |
|---|---|
| `APPLE_CERT_BASE64` | `base64 < cert.p12 \| pbcopy` (export Developer ID cert from Keychain Access first) |
| `APPLE_CERT_PASSWORD` | password set when exporting the .p12 |
| `APPLE_ID` | Apple ID email used for notarization |
| `APPLE_TEAM_ID` | 10-char Team ID |
| `APPLE_NOTARIZE_PASSWORD` | app-specific password from [appleid.apple.com](https://appleid.apple.com) |
| `MINISIGN_PRIVATE_KEY` | full content of `~/.ferrispass/minisign.key` - paste **both lines** including the `untrusted comment:` header. Generated by `scripts/setup-minisign.sh`. |
| `MINISIGN_PASSWORD` | passphrase you typed when running `scripts/setup-minisign.sh`. Used by the release pipeline to sign update bundles for the in-app auto-updater. |

See [`docs/release-process.md`](./docs/release-process.md) for the full release workflow, common failure modes, and minisign-key backup strategy.

If you'd rather keep signing material off GitHub, leave the secrets unset and run `scripts/build-mac.sh` locally instead. The release workflow only fires on tag pushes, so until you set the secrets it won't run successfully - that's the intended fail-safe.

## Author

Created and maintained by [Elias Tilegant](https://github.com/elias-tilegant).

## License

FerrisPass is licensed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [LICENSE](./LICENSE) for the full text.

That matches the convention of the broader KeePass-compatible ecosystem (KeePass2, KeePassXC, Bitwarden are all GPL).

This means: anyone distributing a modified FerrisPass binary must publish their source modifications under the same terms - a deliberate guarantee for a security-critical app.
