# Release Process

End-to-end checklist for cutting a `v0.x.y` release. Read once before your first release; use as a runbook for subsequent ones.

## Pre-release checklist

Run before bumping the version:

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked                              # every test green
cargo audit
# House style: plain hyphens, no em or en dashes. Both scans must be empty.
git ls-files -z | xargs -0 grep -nIE $'\u2014|\u2013'
git log --format='%B' origin/master..HEAD | grep -En $'\u2014|\u2013'
git status                                       # working tree clean
git pull --rebase origin master                  # in sync with remote
```

The format, clippy, test, audit and dash checks are CI gates too, so a failure
in any of them here is a failure there. The last two lines are not: nothing in
CI can tell you your working tree is dirty or your branch is behind.

The dash rule covers commit messages as well as files, so it takes two scans:
the first reads the working tree, the second reads the messages of the commits
this release adds. The first scan asks git for the file list rather than
naming directories: the list it used to carry left out `scripts/`, and two
build scripts kept their dashes through a whole release cycle because of it.
macOS ships BSD grep, which has no `-P`, hence the `$'...'` escapes rather
than a Perl pattern, and `-E`, because `\|` is a literal in a basic regular
expression there: written as `$'\u2014\|\u2013'` the scan matched nothing at
all and passed on files that were full of dashes. The test count is deliberately not written
down here: a number in a checklist is wrong by the next commit, and a stale
one teaches the reader to ignore the line.

`cargo test` already runs the CLI binary as a process over a vault written to
disk (`tests/vault_round_trip.rs`), because a green unit suite has never
caught a broken parse path: the units hand each other in-memory databases and
never serialise. It is the test-profile binary, not the signed one in the app
bundle, and both halves use the same pinned keepass library, so it proves the
parse path and not the format. The two things it cannot do are below: run the
binary you are about to ship, and read the file with a second implementation.

```sh
cargo build --release --locked
work=$(mktemp -d) && trap 'rm -rf "$work"' EXIT INT TERM
cargo run --release --example make_test_vault -- "$work/test.kdbx"   # prompts
./target/release/ferrispass-cli --vault "$work/test.kdbx" \
    --format json entry list                                          # prompts
```

Both commands prompt without echo, so the password is never in an argument,
never in the shell history and never in a file. The scratch directory is
private to the user and removed when the shell leaves this block, including
on failure and on Ctrl+C.

Open the same file in KeePassXC afterwards and check the entries, the group
tree and any custom icons survived. Copy it out of `$work` first, or run the
KeePassXC step before leaving the shell. The KDBX write path is a pinned fork,
and reading it with a second implementation is the only thing that proves it.

## GPUI supply chain (on every GPUI bump)

GPUI and GPUI Kit come from crates.io: `gpui`, `gpui_platform` and their parts are the official crates of Zed, and
`gpui-component`, `gpui-base`, `gpui-component-macros` and `gpui-kit-assets` are published by Longbridge. One crate of the Kit,
`gpui-pre-macros`, still comes from the time before the official crates. Every change of these pins in `Cargo.toml` is checked
before the lock change is committed:

```sh
scripts/fetch-crates.sh      # the archives, and what one build script asks for
scripts/verify-gpui.py       # "all of it holds", exit 0
cargo audit
```

`verify-gpui.py` needs Python 3.11, and the `python3` of Xcode is 3.9. It reads the archives as they are, and builds and runs
nothing out of them; only the `cargo tree` it asks at the end may unpack one, into cargo's own folder. It holds each crate against
the commit of its release:

- the archive is the one `Cargo.lock` names, by its checksum, and comes from crates.io;
- it names the commit of the release (`.cargo_vcs_info.json`), was not published with changes nobody committed, and the tag on
  GitHub is still that commit;
- every file in it is the file of that commit and is there once. git's own ids are compared, so only a few files are fetched;
- it is built with what the manifest in the commit says, under the name and version of the lock. cargo writes a manifest of its own
  into each archive, so that one is compared on its own, key by key: `COMPARED` has those that decide what is built or that the
  code can read, and `DECIDES_NOTHING` the rest. A key in neither list fails the run until somebody has looked up what it does;
- nothing is built that nobody turned on: `inspector`, `hot-reload`, speech, the web view and the other crates in
  `NEVER_BUILT` and `FEATURES_OFF`, and our manifest does not name `gpui-kit`;
- the lock that `gpui_platform_apple` ships has a checksum for each crate, see below. It is the one of our lock where both name
  the same version, and its `gpui` is ours.

A new crate whose name begins with `gpui`, `zed-` or `zed_` fails the run until somebody says where it comes from.

On a bump:

1. Change the pins, and let cargo change no more than it has to: `cargo update -p gpui --precise <version>` and the same for the
   others. No blanket `cargo update`.
2. Look up the commit of each release tag and write tag and commit into `RELEASES` at the top of the script. Run it.
3. Read what changed between the two tags where it reaches out: build scripts, macros, network, processes, files, `unsafe`,
   the pasteboard, the keyboard.
4. A crate that names no commit goes into `READ_BY_HAND`, with the checksum of the archive somebody has read, the commit it was
   taken from and the files that differ there. Read those files.
5. Recheck [the capability matrix](gpui-matrix.md): the line numbers move, and sometimes what they say.

Result for GPUI 0.3.0 and GPUI Kit 1.1.0, checked on 26 December 2026: 2,854 files are those of their commits, and every crate is
built with the manifest of its commit. `gpui-pre-macros` 0.3.16 names no commit. It is the macro crate of zed@344bcda with one
addition: it can rewrite paths to the `gpui-kit` facade. That does nothing unless the crate being compiled names
`gpui-kit` in its manifest, which is why FerrisPass cannot list `gpui-kit` even as a dev-dependency. No crate opens a
connection while the app runs, only `hot-reload` would, and that is off.

One build script calls cargo, and cargo may fetch crates for the answer. [Building without a
network](gpui-matrix.md#building-without-a-network) says which and what holds them. Therefore `scripts/build-mac.sh` and CI fetch first
and then build with the network off, in CI the tests as well. Only running them has it, because some talk to this Mac:

```sh
scripts/fetch-crates.sh
scripts/without-network.sh cargo build --locked --release
```

If that build fails with "Operation not permitted" or "--offline was specified", a build script wanted something from elsewhere.
Find out which and what before anything else.

## Commit message conventions

The Release-page body is auto-generated from commit messages by [git-cliff](https://git-cliff.org), driven by `cliff.toml` at the repo root. Prefix each commit with a Conventional-Commits-style tag so it lands in the right section. A hand-written note for the tag, `docs/release-notes/<tag>.md`, goes above the generated list; [`docs/release-notes/README.md`](./release-notes/README.md) says what belongs in it.

| Prefix | Section | Example |
|---|---|---|
| `feat:` | Features | `feat(sync): per-vault sync intervals` |
| `fix:` | Bug Fixes | `fix(merge): preserve UUIDs` |
| `perf:` | Performance | `perf(ui): debounce search input` |
| `docs:` | Documentation | `docs: add architecture diagram` |
| `refactor:` | Refactoring | `refactor: extract sync helper` |
| `build:` | Build & Tooling | `build: bump cargo-packager-updater to 0.3` |
| (no prefix or unknown) | Other Changes | `add Author section to README` |
| `chore:` / `ci:` / `test:` / `style:` / `release:` | **skipped** | not surfaced in release notes |

Optional scope in parentheses (`fix(merge):`, `feat(ui):`) - purely documentary; doesn't affect rendering, but useful for `git log --grep`.

**Preview before tagging:**
```sh
brew install git-cliff      # one-time
git-cliff --unreleased --tag vX.Y.Z
```
Prints the exact markdown that will appear on the Release page. If the output looks empty or stuffs everything into "Other Changes", check that recent commits use the prefixes above.

## Bumping the version

Single source of truth is `Cargo.toml`'s `[package].version`. Everything else (Welcome footer, About box, .app Info.plist, update manifest) reads it via `env!("CARGO_PKG_VERSION")` or `sed`-substitution at build time.

`Info.plist` gets the numeric part only, because Apple allows nothing but
numbers and periods in its two version keys: for `0.10.0-pre.3` both
`CFBundleShortVersionString` and `CFBundleVersion` read `0.10.0`, so Finder
shows a test build as 0.10.0. The About box, the Welcome footer, the file
names, `update.json` and the download URL keep the full version, and the
updater compares the version compiled into the binary, not the bundle's.
Without a suffix, as for every 0.9.x, both keys carry the version unchanged.

A release needs its words first: `news/X.Y.Z.json`, in English and German, is
what the app says about the version, and `news/README.md` says how to write
it. They are inside the app and in the signed `update.json`, so they cannot be
added after the tag. Without them the test `a_release_has_its_words` fails and
`scripts/build-mac.sh` stops. A test build, a version with a hyphen, may be
without.

```sh
# Patch (bug fixes only):     0.2.0 → 0.2.1
# Minor (new features):       0.2.x → 0.3.0
# Major (API breaks):         0.x.y → 1.0.0     (don't until you mean it)

# Edit Cargo.toml manually, then:
cargo check                                      # regenerate Cargo.lock with new version
git add Cargo.toml Cargo.lock
git commit -m "release: v0.x.y"
```

## Tagging + pushing

```sh
git tag -a v0.x.y -m "FerrisPass 0.x.y"
git push origin master
git push origin v0.x.y
```

The `v` prefix matters - `release.yml` matches `tags: ['v*']`. Tagging without push to master means CI runs against a commit nobody else can see; not catastrophic but messy.

A test build is tagged on `rebuild` instead, so the branch push is `git push origin rebuild`. Either way the tag only publishes a pre-release; going live is the next section.

## Pre-releases, test builds and going live

Every tag on a tree that carries this release workflow is published as a
GitHub pre-release. The in-app updater asks `releases/latest` for its
manifest, and GitHub resolves "latest" to the newest release *without* the
pre-release flag, so such a tag reaches nobody's installed app on its own.
Shipping a version to everyone is a separate step, taken by hand once the
release page is right:

```sh
gh release edit vX.Y.Z --prerelease=false --latest
```

**Never do this for a tag with a hyphen** (`v0.10.0-pre.3`). Those are test
builds, and they stay pre-releases. The version order is the second guard:
`0.9.x < 0.10.0-pre.N < 0.10.0`, so a tester on a test build is never offered
a 0.9.x as an update, and is offered the release once it is live.

**Older trees still publish as latest.** GitHub runs `release.yml` from the
tagged commit, not from `master`. A tag on a tree without this workflow, such
as `rebuild` before `master` was merged into it, runs the old workflow,
which publishes a full release and makes it latest straight away. For a
test build that means every 0.9.x install is offered it. So check the tree
before tagging it (step 3 below for test builds). A manual run picks its
workflow the same way, from the ref it is started on: start it from
`master`, as `gh workflow run release.yml -f tag=vX.Y.Z` does, never with an
old tag as `--ref`.

After the run, before going live, check the release page:

- the release is marked Pre-release and carries the disk image, both
  archives, `update.json`, a `.minisig` file for each of these four, and
  `SHA256SUMS`;
- the hand-written note, if there is one, sits above the generated list;
- the `pre-release-channel` release is still a pre-release and carries
  `update.json` and `update.json.minisig` of the highest version released
  so far: this tag's, unless a higher one is already out, which the run
  reports in a notice.

**0.9.x fixes** come from `master` and take exactly this path: tag, check,
then mark the release latest.

**Test builds** come from `rebuild`, and `rebuild` is tagged for nothing else:

1. Set the version in `Cargo.toml` to `0.10.0-pre.N` and commit it as
   `release: v0.10.0-pre.N`.
2. Add a short build note, `docs/release-notes/v0.10.0-pre.N.md` (what goes
   into it is in [`docs/release-notes/README.md`](./release-notes/README.md)),
   in that commit or before it.
3. Check that the commit you are about to tag has this workflow; nothing
   printed means stop and merge `master` into `rebuild` first:

   ```sh
   git show HEAD:.github/workflows/release.yml | grep -q 'prerelease: true' && echo ok
   ```

4. Tag and push as above, with `rebuild` in place of `master`.

Testers install them from the release page; they are never marked latest.

**A release candidate** carries its real version number, without a suffix,
and stays a pre-release while the test group uses it. Going live is the same
`gh release edit` on that same release; nothing is rebuilt.

**The pre-release channel.** After publishing, a job of its own runs
`scripts/update-channel.sh`. It finds the highest version among the
published `v*` releases that carry `update.json` and `update.json.minisig`,
and makes a permanent release named `pre-release-channel` hold exactly that
pair. The channel only moves forward: a 0.9.x fix tagged after a test build
leaves the test build's manifest in place, and the run says so in a notice.
Versions are compared by SemVer precedence (`scripts/semver-compare.py`),
which ranks `0.10.0-pre.3` below `0.10.0`; `sort -V` gets that wrong. The
release's tag has no `v`, so it never starts the workflow. The app does not
read this release yet; test builds will, to find the next test build, while
builds without a suffix keep reading only `releases/latest`. The release has
to exist, as a pre-release, before the first tag that runs this workflow;
create it once:

```sh
gh release create pre-release-channel --prerelease \
    --title "Pre-release channel" \
    --notes "Holds the update manifest of the highest version released so far. Do not delete."
```

It must stay a pre-release: as a full release it could become latest and
hand test builds to every installed app, so the channel job fails if it is
not one. Files that have not finished uploading count as missing, in the
channel and in the releases, and a `v*` release whose tag is not a version
is skipped with a warning. The job fails, and leaves the channel alone,
when `pre-release-channel` is missing, is not a pre-release, holds any
file but those two, or holds a lone manifest above every release, and when
a manifest or a version cannot be read or a release's manifest names
another version than its tag. If `pre-release-channel` was missing, create
it and re-run the failed channel job; the release itself is already up as a
pre-release and is not touched again.

Because every run looks at all releases, not only the one it published, a
later run puts right whatever an earlier one left behind. A channel job may
have been cancelled while it waited: only one runs at a time, and a newer
one replaces one that is still waiting. A release may have been re-run and
signed again. Or an upload may have broken off: `gh release upload
--clobber` deletes the old files before it uploads the new ones, so that
leaves the channel empty or holding one of the two files. A lone manifest
still says its version, and the channel moves on from there as from a pair.
A lone signature says nothing, but every pair in the channel came from a
release, so the highest release is not lower, and its pair goes in. The
same script runs by hand with `gh` logged in to an account that may edit
releases:

```sh
scripts/update-channel.sh elias-tilegant/ferrispass
```

It never moves the channel back. To point it at an older release, for
instance to withdraw a test build, first take `update.json` and
`update.json.minisig` off the withdrawn release (or delete the release), so
no later run moves the channel forward to it again, then copy the older pair
over by hand:

```sh
gh release delete-asset vX.Y.Z-pre.N update.json
gh release delete-asset vX.Y.Z-pre.N update.json.minisig
gh release download vX.Y.Z --pattern 'update.json*' --dir channel
gh release upload pre-release-channel channel/update.json channel/update.json.minisig --clobber
```

Two things this relies on:

- Re-running the workflow for a version that is already live sets the
  pre-release flag again, because the publishing step always does, and takes
  the version off "latest". Mark it latest again afterwards.
- Immutable releases stay off for this repository (Settings, General,
  Releases). The publishing step creates a pre-release first and uploads the
  files to it afterwards, and the channel release is rewritten on every tag;
  an immutable release allows neither.

The same order means that when an upload fails, the run fails with the
pre-release already visible and some files missing. It reaches no installed
app, but testers could see it. Re-run the failed publish job, which uploads
the files again, and check the release page before anyone is pointed at it.

## What the pipeline does

`release.yml` uses separate build, notes, signing, publishing and channel jobs. The
build and notes jobs never receive the updater private key. The notes job
puts the tag's hand-written note, if there is one, above the generated list.
The isolated signing job treats the combined notes as bounded data, verifies
the payload size, and only then signs the payload and complete manifest.
It also signs the disk image with the same key and writes `SHA256SUMS` for
the disk image and both archives. The updater reads neither; they are for
anyone who downloads the disk image by hand, such as a tester going back to
a 0.9.x release:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
minisign -V -p bundle/minisign-pub.txt -m FerrisPass-X.Y.Z-arm64.dmg
```

Stages, with rough timing:

| # | Stage | Time | Failure modes |
|---|---|---|---|
| 1 | Fetch the crates, then `cargo build --release --target aarch64-apple-darwin` without a network | 3-7 min | code errors (caught by CI before tagging if you ran `cargo test` first) |
| 2 | Compile `bundle/icon/AppIcon.icon` into `Assets.car` (actool) | <10 s | icon folder missing or actool older than 26 → script exits early; actool writes no `Assets.car`, or one with the icon in a single appearance → script stops before signing |
| 3 | Assemble `.app` bundle, render `Info.plist` | <1 s | - |
| 4 | Codesign with Developer ID + Hardened Runtime | <5 s | cert not in Keychain (CI: `APPLE_CERT_BASE64` invalid) |
| 5 | Build DMG via `create-dmg` | 10-30 s | - |
| 6 | Codesign the DMG | <5 s | same as step 4 |
| 7 | Notarize via `xcrun notarytool submit --wait` | 1-5 min | Apple's queue. Rejection = read the notarization log carefully |
| 8 | Staple notarization ticket | <5 s | - |
| 9 | Generate `.app.tar.gz` + unsigned `update.json` with exact payload size and the words from `news/` | <10 s | `jq` missing or archive creation fails. A release without words stops before stage 1 |
| Sign | Check the disk image's notarization ticket, inject notes, sign payload, then the complete manifest, then the disk image; write `SHA256SUMS` | <10 s | disk image without a valid ticket; minisign key missing, malformed, or payload size mismatch |
| End | `softprops/action-gh-release@v2` publishes a pre-release with the files | <30 s | `permissions: contents: write` not granted; a file missing from `signed-release` (the step stops before creating the release); an upload failing after the release is created (see above) |
| Channel | Point `pre-release-channel` at the highest release with a manifest, one run at a time | <30 s | `pre-release-channel` missing, not a pre-release, or holding anything but the manifest and its signature (see above) |

Total wall-clock: usually 8-12 minutes.

## Common failure modes

### "base64 conversion failed - was an actual secret key given?"

The signing job's `MINISIGN_PRIVATE_KEY` GitHub Secret is malformed. Most often: the user pasted only the second line of `~/.ferrispass/minisign.key` (the base64 blob) without the `untrusted comment:` header line.

**Fix:**
```sh
cat ~/.ferrispass/minisign.key | pbcopy
```
Then update the GitHub Secret with the full clipboard content. Re-run the workflow via Actions → failed run → "Re-run failed jobs."

The pre-flight check in `release.yml`'s "Stage minisign private key" step now catches this case before anything is signed and prints a clear remediation message.

### "errSecInternalComponent" during codesign

Step 4 or 6. The Developer ID cert was imported but the keychain password isn't unlocked, or the cert lacks the matching private key.

**Fix:** verify locally that `security find-identity -v -p codesigning | grep "Developer ID Application"` returns the cert. If empty, re-export the .p12 from your Mac's Keychain Access **with the private key included** (cmd-click both items before exporting).

### Notarization rejected

Step 7. `xcrun notarytool` returns status `Invalid`. Read the log:

```sh
xcrun notarytool log <submission-id> --keychain-profile ferrispass-notarize
```

Common causes:
- Hardened Runtime not enabled (we always pass `--options runtime`, so unlikely)
- Binary not signed with the right cert (check Step 4)
- Embedded helper binary unsigned (we have none, but watch for this if you add Sparkle/etc later)

### "permission denied" creating GitHub Release

Step End. The workflow lacks `contents: write` permission. Already set in `release.yml`'s `permissions:` block; only an issue if someone removed it.

### Users report duplicate entries after sync

Symptom: a single entry created in KeePass2 (or another KeePass client) shows up two, three, or more times in FerrisPass after a sync round-trip - and the counts grow with each cycle. The duplication is real (in the .kdbx file), not a UI artefact.

Root cause: pre-v0.2.1 builds had a bug in `src/keepass/merge.rs::add_entry_under` that re-randomised UUIDs on remote-only entry imports. Other clients then saw the entry as "new on the cloud" on every cycle and kept their own original copy alongside, producing exponential duplication. Fixed by making the fork expose the fields the import needs and rewriting `add_entry_under` to preserve the source UUID.

Recovery for users on a corrupted vault is documented in §"v0.2.1 release: cleanup recipe for affected users" below - they need a one-time manual deduplication; the code fix only stops the bleeding.

## Recovery: re-tagging a botched release

If the pipeline failed before creating the GitHub Release, no cleanup needed - just fix the issue, re-run the failed job. The tag stays put.

If the pipeline succeeded but the build was bad (e.g., regression slipped through), don't move the tag in place. Push a patch:

```sh
# Edit Cargo.toml: 0.x.y → 0.x.(y+1)
git commit -am "release: v0.x.(y+1) - fix <thing>"
git tag -a v0.x.(y+1) -m "FerrisPass 0.x.(y+1)"
git push origin master --tags
```

Existing v0.x.y installs will see the new release on their next auto-update check once it is marked latest (see "Pre-releases, test builds and going live").

If the tag was pushed but no Release was ever created (workflow failed early), it's safe to delete + re-push:

```sh
git tag -d v0.x.y
git push --delete origin v0.x.y
git tag -a v0.x.y -m "FerrisPass 0.x.y"
git push origin v0.x.y
```

Don't do this once any user has installed `v0.x.y` - re-tagging the same name on a different commit makes future bisects miserable.

## Minisign-key backup strategy

The minisign private key at `~/.ferrispass/minisign.key` is **irreplaceable**. If you lose it:

- Every installed FerrisPass refuses to apply updates from a new key (the public key is embedded at compile time; old installs only trust the old key)
- The fix is "reinstall from scratch" for every user - which, for an auto-updating app, defeats the purpose

Store at least two copies, in different physical locations, encrypted at rest:

| Location | Form | Why |
|---|---|---|
| Password manager (1Password / Bitwarden / KeePass itself) | `~/.ferrispass/minisign.key` content + passphrase as a "secure note" | Always with you, encrypted by your master password |
| Encrypted external drive | `minisign.key` file + passphrase in a separate file | Survives laptop loss / drive failure / OS reinstall |

Rotate **only** when there's evidence of compromise. Rotation is a release-blocker for old installs, so it's an emergency-only operation.

## Manual local build (skip-notarize)

For testing changes without burning ~5 minutes on Apple's notarization queue:

```sh
scripts/build-mac.sh --skip-notarize
```

Outputs `dist/FerrisPass-X.Y.Z-arm64.dmg` that opens with a Gatekeeper warning (signed but not notarized). Useful for verifying the icon, app start-up flow, etc., before committing to a real release.

The build needs full Xcode 26 or newer, selected with `xcode-select`: `actool`
compiles the app icon, and the Command Line Tools alone have none. Right after
cargo, the script stops if a binary it copied is not the one cargo left in
`${CARGO_TARGET_DIR:-target}/aarch64-apple-darwin/release`, or if the dep-info
file cargo wrote next to it (`ferrispass.d`, `ferrispass-cli.d`) is missing,
names no file in this checkout, or names a file that no longer exists or is
newer than the binary.
The dep-info lists what cargo compiled into the binary, so a change to a test
module alone does not stop the build.

Before cargo builds anything, `scripts/library-list.py` lists the Rust libraries
that a release links, with the texts of their licenses, for the window "About
FerrisPass". It needs `python3`, which comes with Xcode, and stops the build when
it finds no text for a license or cannot read what a crate says about it. A crate
without a text for the MIT or the Apache license gets ours, and the log has a line
for each. If a new one is there, look into the crate: it may have a license that
the script does not find.

`--skip-notarize` leaves out notarization, stapling and the final Gatekeeper
check, and still builds the updater artefacts: `.app.tar.gz`, the CLI archive
and an unsigned `update.json`, the same files a notarized build produces. It
never signs them on its own, even with a key in `~/.ferrispass/`: a signed
manifest is what installed apps accept, and it should only exist for a build
Apple has checked. For the same reason `scripts/build-mac.sh --sign-update`
signs only when `xcrun stapler validate` passes on the disk image, which it
does once the notarization ticket is stapled. To try the signing step on an
unnotarized build, use a throwaway key, never the real one, and set
`FERRISPASS_ALLOW_UNSTAPLED=1`. The script refuses the override unless
`MINISIGN_KEY` names a key, and one other than `~/.ferrispass/minisign.key`:

```sh
minisign -G -W -p /tmp/test.pub -s /tmp/test.key         # throwaway, no passphrase
FERRISPASS_ALLOW_UNSTAPLED=1 MINISIGN_KEY=/tmp/test.key scripts/build-mac.sh --sign-update
```

It ends with an error there, because the result is checked against the real
public key in `bundle/minisign-pub.txt`. That check is the point: nothing
signed with a throwaway key passes for a release. Delete `dist/` afterwards.
Unsigned manifests are rejected by the application.

## v0.2.1 release: cleanup recipe for affected users

The duplicate-entries sync bug (see §Common failure modes) was fixed in v0.2.1, but already-corrupted vaults won't auto-heal - the duplicates are real bytes in the .kdbx file, the fix only stops new ones from appearing. Paste the following into the GitHub Release body for v0.2.1 so users running the affected v0.2.0 know what to do:

> **⚠️ One-time cleanup needed if you hit duplicate entries**
>
> Earlier FerrisPass builds (v0.2.0 and before) had a sync bug that accumulated duplicate entries on cross-client merges with KeePass2 / KeePassXC. The bug is fixed in this release, but existing vault files may already contain duplicates that won't disappear on their own. To clean up:
>
> 1. In KeePass2 or KeePassXC, open your `.kdbx` file
> 2. Sort entries by Title and identify duplicates (typically same title, possibly identical fields)
> 3. Delete the older copies (keep the most recent per logical entry; "Last Modified" column helps)
> 4. Save and let the change propagate to the cloud
> 5. In FerrisPass: Settings → Sync → Disconnect, then reconnect from scratch (Welcome screen → Connect OneDrive → pick the cleaned file)
> 6. Subsequent syncs will not produce new duplicates
>
> Vaults that were never synced cross-client are unaffected.

## See also

- [`SECURITY.md`](../SECURITY.md) - threat model, vulnerability reporting
- [`docs/architecture.md`](./architecture.md) - module layout, data flow, state pattern
- [`scripts/build-mac.sh`](../scripts/build-mac.sh) - the actual pipeline implementation
- [`.github/workflows/release.yml`](../.github/workflows/release.yml) - CI orchestration
