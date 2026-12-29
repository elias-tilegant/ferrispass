# Architecture

This page says which folder does what, how the parts work together and which rules hold everywhere. [CONTRIBUTING.md](../CONTRIBUTING.md) says how to build and test.

These pages have the details:

- [Saving and syncing](how-it-works/saving-and-syncing.md)
- [Unlocking, locking and Quick Access](how-it-works/unlocking-and-quick-access.md)
- [The interface](how-it-works/interface.md)
- [GPUI on macOS](how-it-works/gpui-on-macos.md)

What FerrisPass promises about secrets is in the [security contract](security-contract.md). A change that breaks one of these promises is a bug.

## Folders

FerrisPass is one crate with two programs, the app (`src/main.rs`) and the command line tool (`src/bin/ferrispass-cli.rs`). It has no build script.

```text
src/
  app/           the state and what works without a window
    state/       AppState, one file for each concern
    services/    clipboard, settings, lock, shortcuts, menu bar item
    editor/      what the entry editor knows and checks
    registry/    the commands: name, keys, where each one appears
    kinds/       what an entry is: login, SAP system, server, card, Wi-Fi
    search/      ranking of search results
    health/      what the Security page finds
    import/      passwords from another program, out of the file it exports
    unlock/      unlocking with a password or Touch ID
    start/       making or opening the first vault, joining a shared one
    connect/     connecting a vault to a cloud
  keepass/       reading and writing KDBX, merging two copies, passwords
  domain/        the vault as the windows read it
  sync/          OneDrive, SharePoint and iCloud Drive, sign-ins, HTTP
  ui/
    ds/          the design system: tokens, components, glyphs, motion
    vm/          view models: what a window shows and decides
    windows/     one module for each window
    screens/     lock screen, vault switcher, "Not saved"
    shell/       the root view of the main window
  autotype/      typing into other apps
  biometric/     Touch ID and the keychain item behind it
  launch/        signing in to SAP GUI
  platform/      one file for each macOS API
  i18n/          text keys, dates and numbers
  news/          what the app says about its own versions
  update/        finding, checking and installing an update
  about/         version and licenses for "About FerrisPass"
  cli.rs, cli/   the commands of ferrispass-cli and their JSON
  cli_install.rs the link in /usr/local/bin
  clipboard.rs   copying a secret and clearing it
  custom_icon.rs the only decoder for icons stored in a vault
  favicon.rs     fetching website icons from DuckDuckGo
  session_lock.rs  screen lock, sleep and user switch

assets/          fonts, glyphs, theme
bundle/          Info.plist, entitlements, app icon, public update key
design/          tokens.json and the glossary
locales/         all text, in English and German
news/            what each version brings, for the app
examples/        design gallery and two tools for vault files
scripts/         the checks, release build and supply chain checks
tests/           tests that need a file, a process or the whole source
```

`domain/` is not free of secrets. A protected custom field is there in plain text, as in the vault it came from. `Debug` prints none of it.

## State

`AppState` in `src/app/state/` holds what the app knows: the open vaults, how the last save and the last sync went, the list of known vaults, the update. It is one GPUI entity. The type is in `mod.rs`, and its methods are split by concern into the files next to it. Each concern has an enum for its status, such as `VaultStatus`, `SaveStatus`, `SyncStatus` and `UpdateStatus`.

Only methods of `AppState` change it. Views read it, and call a method or send an action when the user does something.

Anything slow runs in the background and comes back to the state:

```rust
pub fn start_something(&mut self, cx: &mut Context<Self>) {
    self.status = Status::InFlight;
    cx.notify();                           // draw the waiting state

    let task = cx.background_spawn(async {
        do_blocking_io()                   // network, disk, key derivation
    });
    cx.spawn(async move |this, cx| {
        let result = task.await;
        this.update(cx, |state, cx| {
            state.status = match result { /* how it ended */ };
            cx.notify();                   // draw the result
        }).ok();
    }).detach();
}
```

`cx.background_spawn` uses a thread pool, `cx.spawn` the main thread. Both stop when their task is dropped, unless it is detached. While the background task runs, the vault can be locked, closed or connected somewhere else, so check that the result still belongs to what is open. `try_restore_sync_binding` in `src/app/state/binding.rs` is a good one to copy: it checks its session, and the part after the wait is a function of its own that tests can call.

## Opening a vault

`AppShell::submit_password` takes the password out of the field and moves the state to `Opening`. In the background `KeePassRepository::open` hashes the password, drops it, derives the key and decrypts the file. What comes back is a `VaultDocument`: the decrypted database, its key, and a `VaultSnapshot` for the windows to read. If the attempt is still the current one, the state becomes `Open` and the vault is drawn. Touch ID and Quick Access go through the same functions in `src/app/unlock/`.

## Without a window

Closing the main window hides it, and the app keeps running. It also locks the vaults, unless that is turned off in the settings. What has to work then is in `src/app/services/`, such as the clipboard, the settings, the lock with its idle check, the global shortcuts and the menu bar item. `services::lock::lock_all` is the only way to lock. It does all of its work at once and does not wait for a view.

## Windows and view models

GPUI draws by building a new tree of elements for each frame that needs one, and `cx.notify()` requests that. `AppShell` in `src/ui/shell/` is the root of the main window. It has the lock screen, the dialogs over a vault, and the commands. While a vault is open it draws `MainView` from `src/ui/windows/main/`.

A view model in `src/ui/vm/` works out what a window shows. A view model draws nothing, so its rules are tested without a window. The view calls `refresh` when something has changed, draws the result and sends commands back. The main window and Quick Access read the vault through `src/app/state/read.rs`, which lends it out and changes nothing. Each has a search and a selection of its own.

Two rules hold for the model of the main window:

- It holds no secret. It says that an entry has a password or a one-time code, and the view reads the value while it draws. A test names every field of the model, so a new field does not compile until you have said there whether it holds text.
- It is built once per change. Values that tick, such as a one-time code, are not in it.

## Where a change goes

- Text in the app: a key in `locales/`, in English and German, read with `tr!`. `design/glossary.toml` has the words to use and to avoid.
- A color, a size or a shadow: `design/tokens.json`, see [design/README.md](../design/README.md).
- A command: `src/app/registry/commands.rs`. Keys and menus are bound in `src/app/actions.rs`.
- A macOS API: its own file in `src/platform/`.
- A file FerrisPass keeps on the Mac: in the folder that `sync::config::app_support_dir` returns. Unit tests get a different one.
- Anything that types, copies or starts a program: it needs a stand-in for tests. `tests/architecture.rs` fails without one.

## Where secrets are

While a vault is unlocked, or locked with changes that are not saved yet, the decrypted entries and the key are in the memory of the process. Of the master password only the SHA-256 is kept, which KDBX needs to save the file again. What somebody was typing in the editor at a lock waits in memory as well, [encrypted](security-contract.md#an-entry-you-have-not-saved).

Touch ID, once you turn it on for a vault, keeps the master password in the login keychain. To sign in to SAP GUI, FerrisPass writes the password of that entry to a file that only your macOS account can read, and deletes it after 30 seconds by default, and when it locks or quits. The security contract says what guards [the keychain item](security-contract.md#touch-id-and-the-login-keychain) and [the file](security-contract.md#signing-in-to-sap-gui).

`~/Library/Application Support/ferrispass/` holds no passwords and no tokens:

| File | What it holds |
|---|---|
| `settings.json` | the settings |
| `recent.json` | the paths of your vaults |
| `made-here.json` | which vaults were made on this Mac, and how often you have typed their passwords |
| `biometric.json` | which vaults use Touch ID |
| `sync/<hash>.json` | where a vault is in the cloud, and the account |
| `security/<hash>.json` | the notices you have hidden, and the last day of somebody who leaves |
| `last-update-look.json` | the last check for an update |
| `version-seen.json` | which versions have run here |

The keychain has two services. `ferrispass-sync` holds the sign-ins to Microsoft, one for each account. `ferrispass-biometric` holds the master passwords for Touch ID. The access token that comes from a sign-in is only in memory and is valid for about an hour.

The cloud gets the encrypted `.kdbx` file and never the master password.

## The command line tool

`ferrispass-cli` opens and saves a vault with the same code as the app. It does not start the app or talk to it, so the two are separate processes that can work on one vault at the same time. Saving checks whether the file has changed since it was read, and the sync settings have a lock that both use.

Two rules shape its commands. A change is saved only with `--commit`. A secret is printed only to a terminal; for a script, `run` passes it straight to the program that needs it. Scripts rely on [cli.md](cli.md): do not change the error codes, exit codes and JSON fields it describes.

## The fork of keepass-rs

FerrisPass uses a [fork of keepass-rs](https://github.com/elias-tilegant/keepass-rs), because KeePassXC and KeePass could not open the KDBX 4 files the original wrote. The fork also merges attachments and custom icons. An entry only holds their ids, and two files can use one id for different things. So the merge copies the data along and changes ids where it has to. What a merge could not do comes back as a `MergeWarning` enum, so that no decision depends on the wording of a message.

`Cargo.toml` names the exact commit. Before you change it, open and save a vault in FerrisPass, KeePassXC and KeePass in turn and check that nothing is lost. Do the same with two copies that differ.

Never call `EntryMut::track_changes` or `edit_tracking`; `clippy.toml` forbids both. They put the newest of the earlier versions first, and KeePass and KeePassXC expect it last. KeePassXC removes versions from the front, so it would throw away the password you have just replaced. Use the functions in `src/keepass/history.rs`.

## Network

All HTTP goes through `src/sync/http.rs`. It has the only Tokio runtime, and everything else runs on GPUI's scheduler. There are two clients, which differ only in how long they wait. Both use the system proxy and the certificates that macOS trusts.

| For | Connect | In total |
|---|---|---|
| Sign-in, file information, update manifest, website icons | 10 s | 30 s, less for icons |
| Vaults and update downloads | 10 s | 1 h, and 120 s without progress |

## Unsafe code

The lint `unsafe_code` is set to `deny`. New `unsafe` goes into a module of its own in `src/platform/`, with the reason at its top. `tests/architecture.rs` has the complete list of places and fails when one is added or removed without it.

## Files that need a second look

If you change one of these, ask somebody else to review it:

| File | What a bug there does |
|---|---|
| `src/keepass/document.rs` | saves a damaged vault |
| `src/keepass/document/editing/` | loses a typed password, or says it is saved when it is not |
| `src/keepass/draft_key.rs`, `src/keepass/packed.rs`, `src/app/state/drafts.rs` | makes guessing the master password cheap, leaves a typed password readable behind the lock, or loses an unsaved entry |
| `src/keepass/merge.rs`, `src/keepass/merge/` | loses a change from one of two copies |
| `src/keepass/repository.rs` | shows wrong data or leaks a password |
| `src/app/services/lock.rs` | leaves a vault open |
| `src/app/import/` | loses a password without a word, and the file it was in may be deleted afterwards |
| `src/sync/auth.rs` | sends people to somebody else's sign-in |
| `src/sync/tokens.rs` | writes a sign-in to the disk |
| `src/sync/sign_in.rs` | syncs with the wrong account, or keeps a sign-in too long |
| `src/update/client.rs` | installs an update nobody has signed |
| `bundle/minisign-pub.txt` | cuts every installed app off from updates |
