# Architecture

A reading guide for someone opening the repo for the first time. Aim: 15 minutes to "I know where to add my change."

## Crate layout

Single crate, no build script, everything compiles via `cargo build`. The
`unsafe_code` lint is `deny` rather than `forbid`, because seven modules reach
macOS APIs the safe wrappers do not cover: the Touch ID prompt, the
session-lock notifications, iCloud file coordination, the staged-file
permissions, the update installer, two POSIX calls in the save path and the
window in front and the keyboard, for Auto-Type. Each carries the allow at its
own top or on the one function that needs it, so
`grep -rn 'allow(unsafe_code)' src/` is the complete list; nothing else in the
tree may use it.

```
src/
├── app/        Bootstrap, AppState (the single source of mutable truth),
│               settings + recents persistence, key bindings, time helpers.
│               `editor/` is what the entry editor knows and does, without
│               a window: the form and its changes, the fields of each kind
│               of entry, its files, the folders to choose from, which
│               values can't be right, rules for new passwords, and what it
│               says. Its window is `ui/windows/main/edit/`.
├── domain/     Vault types the UI renders - VaultSnapshot, VaultEntry,
│               VaultGroup. Decrypted, and not secret-free: a protected custom
│               field's value is cleartext here, same trust zone as the
│               entry password. Debug impls redact; the data does not.
├── keepass/    Adapter over the forked keepass-rs crate. Document open/save,
│               two-file merge for conflicts, password generator, snapshot
│               extraction (Database → VaultSnapshot).
├── sync/       Provider-neutral cloud sync. Registry, bindings, SharePoint
│               Graph adapter, and Apple iCloud Drive file adapter.
│               client, per-vault SyncConfig, upload-on-save orchestration,
│               412-conflict handling.
├── autotype/   Global hotkey, matching an entry to the window in front, and
│               typing it. Reads the app from NSWorkspace and the window title
│               through the Accessibility API, on the main thread. The wait for
│               the title is half a second at most. A worker thread then finds
│               out who has the keyboard (`target.rs`), types, and checks before
│               each step that the focus has not moved to another app.
├── news/       What FerrisPass says about its own versions: the words of each
│               version from `news/*.json` and from the signed manifest, which
│               of them one person gets, and when the line after an update is
│               there. No GPUI.
├── platform/   One file per macOS API without a safe wrapper. New `unsafe`
│               code goes here (`tests/architecture.rs` keeps the list).
├── ui/         GPUI views and screens. AppShell is the top-level
│               component that observes AppState and renders the active screen.
│               `ui/vm/` holds view models: what a window shows and decides,
│               as plain data that is tested without a window.
├── update/     Auto-update system. Wraps cargo-packager-updater. Handles
│               manifest fetch, version compare, download + verify + install.
├── cli.rs      Headless command tree, stable JSON envelope, secret-output
│               policy and two-step sync for either provider.
├── cli_install.rs  macOS registration of the bundled CLI in /usr/local/bin.
├── custom_icon.rs  The one decoder for icons stored in a vault: PNG and ICO only, with limits.
├── favicon.rs  DuckDuckGo favicon fetcher (per-entry icon enrichment).
├── lib.rs      Module root.
└── main.rs     Entry point - calls `ferrispass::app::run()`.

src/bin/
└── ferrispass-cli.rs  Thin CLI entry point that delegates to `cli::run()`.

bundle/
├── icon/AppIcon.icon/  App icon, an Icon Composer document (compiled by actool).
├── minisign-pub.txt    Update-signing public key, embedded via include_str!.
└── macos/
    ├── Info.plist          App-bundle metadata (rendered with __VERSION__ substitution).
    └── entitlements.plist  Hardened Runtime entitlements (intentionally minimal).

scripts/
├── build-mac.sh         9-stage release pipeline (build → sign → notarize → manifest).
├── news-for-update.sh   The words of the last versions, for the signed manifest.
└── setup-minisign.sh    One-time keypair generation for update signing.

examples/
├── design_gallery/      Every design system component in all its states, in four modes, two text sizes and two languages, with the glyphs.
├── dump_xml.rs          Decrypts a .kdbx and prints its inner XML.
└── make_test_vault.rs   Writes a small KDBX 4 vault to test against.
```

## Data flow: opening a vault

```
User picks file.kdbx (Welcome screen, or recents list, or ⌘O)
      │
      ▼
  AppState.set_vault_status(AwaitingPassword)
      │
      ▼
User submits password (Unlock screen)
      │
      ▼
  cx.background_spawn:
    KeePassRepository::open(path, password)
      → keepass::Database
      → snapshot_from_database()
      → VaultSnapshot
      │
      ▼
  cx.spawn → AppState.update():
    state.vault = VaultStatus::Open { document, snapshot }
    cx.notify()
      │
      ▼
  AppShell observes AppState change → re-renders → vault screen visible
```

## State pattern

`AppState` (in `src/app/state/`: the type in `mod.rs`, its methods in one file per concern) holds *all* mutable application state in a single `gpui::Entity`. Status is encoded in enums per concern:

- `VaultStatus` - Empty, AwaitingPassword, Opening, Open, LockedPendingSave,
  Error
- `SaveStatus` - Idle, Saving, Saved, Failed
- `SyncStatus` - Disconnected, Idle, Connecting, Restoring, Syncing, Synced,
  Conflict, Failed, Reconnect.
  `Conflict` carries three kinds: entries whose fields, placement or expiry
  diverged, groups whose content or placement diverged, and the database's own
  settings. Entries are decided by the last version both copies had and then
  by time, folders and settings by the clock KDBX keeps for them. A password or
  another secret that both sides have changed reaches the screen, and so does
  everything no clock can rank, because it ties, is missing, or claims a time
  nobody could have written yet. The rules are in
  [differences.md](redesign/differences.md)
- `UpdateStatus` - Idle, Checking, Available, Downloading, ReadyToRestart, Failed
- `FaviconDownloadStatus` - Idle, Running, Finished
- `Overlay` - None, Connect, Settings, AddEntry, EditEntry, AddGroup,
  RenameGroup, Conflict, VaultSwitcher, AddVault, WhatsNew, About

Mutations always flow through `AppState` methods. The pattern is:

```rust
pub fn start_some_async_thing(&mut self, cx: &mut Context<Self>) {
    self.status = Status::InFlight;
    cx.notify();                           // UI re-paints with the loading state

    let task = cx.background_spawn(async {
        do_blocking_io()                   // network, disk, KDF, etc.
    });
    cx.spawn(async move |this, cx| {
        let result = task.await;
        this.update(cx, |state, cx| {
            state.status = match result { /* terminal state */ };
            cx.notify();                   // UI re-paints with the result
        }).ok();
    }).detach();
}
```

Reference implementation: `try_restore_sync_binding` in `app/state/binding.rs`, whose completion body is split out as `apply_sync_binding_restore` so it can be tested. Copy that shape for any new async operation. No line number here: it would be wrong by the next commit.

`AppShell` (in `src/ui/legacy/shell/`, split the same way) is the root of the main window: it has the lock screen, the sheets over a vault and the commands, and draws `MainView` (`src/ui/windows/main/`) while a vault is open. It subscribes to `AppState` via `cx.observe`. AppShell never mutates AppState directly - it dispatches actions or calls public methods on the `Entity<AppState>`.

What has to work without a window lives in `src/app/services/`, one global for each: the clipboard, the settings, the lock with its idle check, the launch files, the global shortcuts, what macOS has allowed (the login item, typing into other apps), the command for Terminal and the menu bar item. `services::lock::lock_all` is the only way to lock.

## Trust boundaries

```
┌─────────────────────────────────────────────────────────┐
│ Process memory (vault unlocked)                         │
│   - VaultDocument (decrypted entries, composite key)    │
│     The master password is reduced to its SHA-256 at    │
│     unlock; the plaintext is not kept                   │
│   - a 0600 launch file while an entry is launching,     │
│     holding that entry's password until it is unlinked  │
│   - SyncBinding (in-flight access token, ~1h TTL)       │
│   - the key that seals an entry at a lock, once an      │
│     editor was open                                     │
├─────────────────────────────────────────────────────────┤
│ The same while the vault is locked                      │
│   - an entry with changes that are not saved, sealed    │
└─────────────────────────────────────────────────────────┘
              │ atomic write (fsync + rename)
              ▼
┌─────────────────────────────────────────────────────────┐
│ Disk: ~/Library/Application Support/ferrispass/         │
│   - settings.json    plain JSON, no secrets             │
│   - recent.json      paths only, no passwords           │
│   - last-update-look.json  a time and a version         │
│   - version-seen.json  versions that ran here, a time   │
│   - sync/<hash>.json site/drive/item ids, no tokens     │
└─────────────────────────────────────────────────────────┘
              │ Security framework (keyring crate)
              ▼
┌─────────────────────────────────────────────────────────┐
│ macOS Keychain                                          │
│   - service: ferrispass-sync                            │
│   - account: id of the Microsoft account, or its        │
│              address while nobody knows the id          │
│   - secret:  OAuth refresh token (long-lived)           │
│                                                         │
│   - service: ferrispass-biometric   (Touch ID only)     │
│   - account: enrolment id                               │
│   - secret:  that vault's master password               │
│     Written only when the user enables Touch ID for a   │
│     vault. See SECURITY.md for what guards it.          │
└─────────────────────────────────────────────────────────┘
              │ HTTPS to Graph, or the local iCloud folder
              ▼
┌─────────────────────────────────────────────────────────┐
│ Cloud (SharePoint via Microsoft Graph, or iCloud Drive) │
│   - .kdbx file (encrypted at rest by FerrisPass)        │
│   - never sees the master password                      │
└─────────────────────────────────────────────────────────┘
```

The cloud only ever sees ciphertext. The master password is consumed once to
build the `DatabaseKey`, which keeps only its SHA-256, the single form KDBX
uses, and zeroizes on drop. The plaintext is not retained. Two exceptions are
deliberate and documented: Touch ID writes the password to the login keychain,
described in SECURITY.md, and launching an entry stages a 0600 file holding
that entry's password until the launcher has read it.

## CLI trust boundary

The CLI opens KDBX files through the same `KeePassRepository` and saves through
the same atomic `VaultDocument` publication path as the GUI. It does not run the
GPUI application or expose a local service.

Human output is intended for terminals. `--format json` wraps every result in
the versioned `ferrispass-cli/v1` envelope for scripts and agents. Entry output
never contains passwords, TOTP seeds or protected custom values. An explicit
entry UUID, field name and `--reveal` are required to read one secret, and only
on a terminal; scripts and agents get secrets through `run --secret-fd`, which
hands them to the program it starts on file descriptors
(`src/platform/secret_fd.rs`).

CLI mutations are applied in memory first and only reach disk with `--commit`.
Sync adds another guard, for either provider: a read-only plan binds the local
ciphertext hash and the remote revision into a token, and the commit
invocation revalidates both before saving or uploading, then checks that the
vault's binding still describes the same relationship before it writes the
config back. The app is a second process holding that file.

## Why a forked keepass-rs

Pinned to the `elias-tilegant/keepass-rs` fork because upstream's KDBX-4 write path produced files unreadable by KeePassXC. The fork carries three interop fixes: AES-KDF UUID handling, omit-None XML field serialization, and base64-encoded timestamp formatting. The pin in `Cargo.toml` is the single source of truth for the exact fork commit; bump it deliberately and re-run interop tests against KeePassXC + KeePass2 before shipping.

### Custom-icon-aware database merge

Icon references travel with entries and groups during a merge while the images
live in a database-local table, so the fork copies the images a merged
reference needs and drops those nothing points at any more. Where both
databases use one `CustomIconUUID` for different images, which happens when two
clients each add an icon offline, the source's id is renamed before any
reference is copied: afterwards there is no way left to tell which side meant
which image.

The fork reports what a merge could not do cleanly as a `MergeWarning` enum
rather than as sentences. FerrisPass decides from those whether a merge lost
anything, and that decision must not depend on wording it does not control.

### Attachment-aware database merge

The fork's database merge translates database-local attachment IDs, copies new blobs, preserves attachment names and current/history references, and reuses equal protected or unprotected values. FerrisPass can therefore resolve local/remote attachment divergence without dropping binaries or leaving dangling references.

Coverage for the fork and FerrisPass proves that the merge preserves:

- attachment bytes and protected/unprotected value state;
- attachment names and per-entry references;
- deduplication and stable reference remapping when database-local attachment IDs differ;
- current and historical entry versions;
- additions, removals, renames, and concurrent conflicts without dangling blobs or lost data.

Continue exercising round trips through FerrisPass, KeePassXC, and KeePass2 with divergent local/remote fixtures when changing this path.

### Order of the earlier versions

KeePass and KeePassXC write the earlier versions of an entry oldest first.
KeePassXC makes room by dropping the versions at the front of that list,
whatever their time, so the order in the file decides what another program
throws away. `src/keepass/history.rs` does the same: a change puts the version
it replaces at the back, and when there are more than the vault's
`HistoryMaxItems` the ones at the front go, second copies first. No time is
compared there. A clock that was ahead once must not make the password somebody
just replaced look like the oldest one.

The fork's `track_changes` puts a new version at the front, and FerrisPass wrote
that order up to 0.9.5. `parse_database_bytes`, which every file the app reads
comes through, puts such a list right by time. It is known by where it begins:
newer versions in front of older ones. Any other list stays as it is, also one
in which a later time goes back. A list of another program that begins with a
version dated ahead looks the same and is turned once. Reading a vault this way
is not a change. The file, its hash and the document's generation stay the same,
and the next save writes the order.

`clippy.toml` forbids `EntryMut::track_changes` and `edit_tracking` for that
reason. Every change goes through `history::archive`, a move through
`archive_and_move`, and a deletion through `history::delete`.

The fork's merge unites two histories by time alone. It puts versions of one
second in once more at every merge, so a device never stopped saving, and it
comes out in another order depending on which copy it started from. `apply_picks`
therefore notes what both copies hold before the merge and applies the order
after it, when the vault has the limit it is going to have. A version both copies
hold keeps the place both have it in, and one only one copy holds stays between
its neighbors there. Where the copies disagree, the one with more versions
decides, and of two as long a rule that is the same from both sides. Versions the
limit drops have no say in the order of the ones that stay. A version the merge
archives beyond the noted ones is kept at the place its time gives it. Both
copies and the result are put in order the way a file is when it is read, because
that is how the next device sees it. The version that loses a conflict is
archived in the copy it comes from, because its attachments and its picture are
only known there.

## Async runtime

GPUI provides its own task scheduler. Two flavors:

- `cx.background_spawn(fut)` - runs on a thread pool. Use for blocking I/O (network, disk, Argon2 KDF). Future is cancelled on drop unless `.detach()`-ed.
- `cx.spawn(fut)` - runs on the foreground render loop. Use to update `Entity` state after a background task completes. Inside the future, call `this.update(cx, |state, cx| ...)` to mutate state safely.

All HTTP goes through `sync::http`, which owns a small Tokio runtime and two
reqwest clients: `metadata_client` for short request/response calls (sign-in,
Graph metadata, the update manifest, favicons) and `transfer_client` for
vault-sized bodies. They differ only in their deadline, so the system proxy and
the native trust store cannot apply to one and not the other. Background tasks
enter the runtime synchronously. That Tokio runtime is the only one: everything else asynchronous in the app runs on GPUI's own scheduler, described above.

| Call class | Connect | Total |
|---|---|---|
| Metadata (sign-in, Graph, manifest, favicon) | 10 s | 30 s |
| Transfer (vault, update bundle) | 10 s | 1 h, plus a 120 s idle cap |

## UI rendering

GPUI is element-based, not retained-tree. Every render of a screen produces a fresh element tree. State changes trigger re-renders via `cx.notify()` on the relevant `Entity`. GPUI Kit (gpui-component, gpui-base) provides h_flex/v_flex layout, theme-aware styling, and ready-made widgets (Input, Slider, Icon).

The lock screen and what is shown in its place or over a vault live in `src/ui/legacy/screens/` (still reachable as `crate::ui::screens`) and follow the convention:

```rust
pub fn render(shell: &AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    // Read state synchronously up front
    let state = shell.state().read(cx);
    let snapshot = state.snapshot();
    
    // Build the element tree
    div().child(...).into_any_element()
}
```

Listeners use `cx.listener(|shell, event, window, cx| ...)` to capture mutations + dispatch back through AppShell or AppState methods.

### View models

Every window keeps what it shows apart from how it looks. A view model in `src/ui/vm/` draws nothing: it turns the state into rows, labels and flags, holds the rules between them, and is tested without a window. The view calls `refresh` when the state changes, draws what it finds and sends commands to `AppState`. Quick access has `ui/vm/panel.rs`, the main window has `ui/vm/main/`.

`ui/vm/main/` reads the vault through `app/state/read.rs`. The functions there take `&self` and lend the open vault out, so a second window can list any place and any search without moving the selection of the first, and without a copy of an entry, which would hold protected values in plain text. Three rules hold for the model:

- **No secret in it.** It says that an entry has a password, a one-time code or a protected extra field. The view reads the value by the entry's id while it draws. A test takes every type of the model apart and looks for marked secrets, so a new field has to be decided on before it compiles.
- **Built once per change.** Each part is kept with a key of what it was made from. Values that tick, such as a one-time code or the time a copy has left, stay out of it.
- **Every key asks first.** `MainWindowVm::hold` says when a key has to wait: on a production system a search suggested, and on the neighbor of an entry that is gone.

See [redesign/p2-07b-window-model.md](redesign/p2-07b-window-model.md) for the order of the list, the rules and what has no source in the data yet.

## Security-critical files

If you're touching one of these, get a second pair of eyes:

| File | Why |
|---|---|
| `src/keepass/document.rs` | Vault save path. Bug here = corrupted .kdbx files. |
| `src/keepass/document/editing/` | Edits the file does not have yet. Bug here = a typed password is gone without a question, or counts as saved. |
| `src/keepass/draft_key.rs`, `src/app/state/drafts.rs` | What is typed into an entry while its vault is locked. Bug here = a guess at the master password gets cheap, or a typed password stays readable behind the lock. |
| `src/keepass/repository.rs` | Vault open + snapshot extraction. Bug here = entries showing wrong data or password leakage. |
| `src/sync/auth.rs` | OAuth device-code flow. Bug = users sign in to attacker-controlled apps. |
| `src/sync/tokens.rs` | Keychain interaction. Bug = refresh tokens written to disk in plaintext. |
| `src/sync/sign_in.rs` | Which sign-in belongs to which vault. Bug = a vault syncs with the wrong account, or a sign-in stays after disconnecting. |
| `src/update/client.rs` | Update install path. Bug = unsigned updates accepted, RCE potential. |
| `bundle/minisign-pub.txt` | The trust anchor for auto-updates. Touching this without intent invalidates every existing install's update path. |

See [`SECURITY.md`](../SECURITY.md) for the threat model and reporting policy.
