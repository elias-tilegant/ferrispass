# Release process

This page covers everything between a finished change and a version that installed apps offer as an update. For a release, go through it from top to bottom. The last sections are for building on your own Mac, for the secrets on GitHub and for forks. `X.Y.Z` stands for the version you are making.

The commands are for zsh on a Mac that can [build FerrisPass](../CONTRIBUTING.md#setting-up). You also need these tools, once:

```sh
brew install gh git-cliff
gh auth login
cargo install cargo-audit
```

## Before you raise the version

Get in sync with GitHub. `git status` must show a clean working tree:

```sh
git switch master
git pull --rebase origin master
git status
```

These checks must all pass:

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo audit
```

These two look for em and en dashes in files and commit messages, and must print nothing:

```sh
git ls-files -z | xargs -0 grep -nIE $'\u2014|\u2013'
git log --format='%B' origin/master..HEAD | grep -En $'\u2014|\u2013'
```

CI runs the checks and the search for dashes too. The two commands use `-E` and `$'...'` because the `grep` in macOS supports neither `-P` nor `\|`.

`cargo test` runs a debug build of the command line tool on a vault (`tests/vault_round_trip.rs`), and the same KeePass library writes and reads the file. So try the release build as well:

```sh
cargo build --release --locked
work=$(mktemp -d) && trap 'rm -rf "$work"' EXIT INT TERM
cargo run --release --example make_test_vault -- "$work/test.kdbx"
./target/release/ferrispass-cli --vault "$work/test.kdbx" \
    --format json entry list
echo "$work"
```

`make_test_vault` and `ferrispass-cli` ask for the password without showing it, so it is in no argument, no file and no shell history. Only your account can open the folder, and it is deleted when the shell ends, even after Ctrl+C.

Before you close the shell, open the same file in KeePassXC and check that the entries, the groups and any custom icons are there. FerrisPass writes KDBX with its own fork of a library, and only a second program can show that others can read the result.

## GPUI supply chain

You can skip this section unless the versions of GPUI or GPUI Kit have changed since the last release.

GPUI and GPUI Kit come from crates.io. `gpui`, `gpui_platform` and their parts are the official crates of Zed. `gpui-component`, `gpui-base`, `gpui-component-macros` and `gpui-kit-assets` are published by Longbridge, and so is `gpui-pre-macros`, an older crate that the Kit still uses. Check every change of these versions in `Cargo.toml` before you commit the new `Cargo.lock`. `verify-gpui.py` needs Python 3.11 or later, and the `python3` of Xcode is 3.9, so install a newer one first with `brew install python`.

```sh
scripts/fetch-crates.sh
scripts/verify-gpui.py
cargo audit
```

`verify-gpui.py` must end with "all of it holds". It reads the archives and neither builds nor runs anything from them. Only the `cargo tree` it calls at the end may unpack one, into cargo's own folder. It compares each crate with the commit of its release:

- The archive is the one `Cargo.lock` names, by its checksum, and comes from crates.io.
- It names the commit of the release (`.cargo_vcs_info.json`) and was not published with uncommitted changes. The tag on GitHub still points to that commit.
- Every file in it is the file of that commit and is there once.
- It is built with what the manifest in the commit says, under the name and version in the lock. cargo writes its own manifest into each archive, so the script compares the two key by key. `COMPARED` has the keys that decide what is built or that the code can read, `DECIDES_NOTHING` the rest. A key in neither list fails the run until somebody has looked up what it does.
- None of the optional parts we leave out is built: `inspector`, `hot-reload`, speech, the web view and the other crates in `NEVER_BUILT` and `FEATURES_OFF`. Our manifest does not name `gpui-kit`.
- The lock that `gpui_platform_apple` ships has a checksum for each crate. Where both locks name the same version, the checksum is the one in our lock, and its `gpui` is ours.

A new crate whose name begins with `gpui`, `zed-` or `zed_` fails the run until somebody adds where it comes from.

To move to a new version:

1. Change the versions in `Cargo.toml`, and let cargo change no more than it has to: `cargo update -p gpui --precise <version>` and the same for the others. Do not run `cargo update` without `-p`.
2. Look up the commit of each release tag and write tag and commit into `RELEASES` at the top of the script. Then run it.
3. Read what changed between the two tags in the parts that reach outside: build scripts, macros, network, processes, files, `unsafe`, the pasteboard, the keyboard.
4. A crate that names no commit goes into `READ_BY_HAND`, with the checksum of the archive somebody has read, the commit it was made from and the files that differ from it. Read those files.
5. Go through [what no compiler error tells you](how-it-works/gpui-on-macos.md#after-an-update-of-gpui).

`gpui-pre-macros` is such a crate without a commit. It is Zed's macro crate with one addition: it can rewrite paths to `gpui-kit`, and does so as soon as the crate being compiled names `gpui-kit` in its manifest. That is why FerrisPass cannot list `gpui-kit`, not even as a dev-dependency. None of the GPUI crates opens a network connection while the app runs. Only `hot-reload` would, and that is off.

One build script calls cargo, which may then download crates. [Building without a network](how-it-works/gpui-on-macos.md#building-without-a-network) says which one. So `scripts/build-mac.sh` and CI fetch the crates first and then build with the network off. CI builds the tests that way too and turns the network on only to run them, because some talk to the Mac they run on.

```sh
scripts/fetch-crates.sh
scripts/without-network.sh cargo build --locked --release
```

If that build fails with "Operation not permitted" or "--offline was specified", a build script wanted something from the network. Find out which one and what it wanted before you do anything else.

## Commit messages

[git-cliff](https://git-cliff.org) makes the list on the release page out of the commit messages, following `cliff.toml`. The prefix of a commit decides the section:

| Prefix | Section | Example |
|---|---|---|
| `feat:` | Features | `feat(sync): per-vault sync intervals` |
| `fix:` | Bug Fixes | `fix(merge): preserve UUIDs` |
| `perf:` | Performance | `perf(ui): debounce search input` |
| `docs:` | Documentation | `docs: add architecture diagram` |
| `refactor:` | Refactoring | `refactor: extract sync helper` |
| `build:` | Build & Tooling | `build: bump cargo-packager-updater to 0.3` |
| `deps:` | Dependencies | `deps: update chrono` |
| none, or another one | Other Changes | `add Author section to README` |
| `chore:`, `ci:`, `test:`, `style:`, `release:` | left out | |

Merge commits are left out as well. A scope in parentheses, as in `fix(merge):`, changes nothing in the list and helps with `git log --grep`.

Look at the list before you tag:

```sh
git-cliff --unreleased --tag vX.Y.Z
```

If it is empty or has everything under "Other Changes", check the prefixes of the latest commits.

A note written by hand, `docs/release-notes/<tag>.md`, goes above the list. [Its README](release-notes/README.md) says what belongs in it.

## Raising the version

The version is set in one place, `[package].version` in `Cargo.toml`. The About window, `Info.plist`, the file names and the update manifest take it from there.

| Kind | When | Example |
|---|---|---|
| Patch | only bug fixes | 1.0.0 → 1.0.1 |
| Minor | new features | 1.0.1 → 1.1.0 |
| Major | breaks what people rely on | 1.1.0 → 2.0.0 |

1. Write `news/X.Y.Z.json`, in English and German, and add it to `INSIDE` in `src/news/words.rs`. It is what the app itself says about the version, and [`news/README.md`](../news/README.md) says how to write it. It is built into the app and into the signed `update.json`, so you cannot add it after the tag. Without it the test `a_release_has_its_words` fails and `scripts/build-mac.sh` stops.
2. If the version needs a note, write `docs/release-notes/vX.Y.Z.md`.
3. Set the version in `Cargo.toml`.
4. Update the lock, test and commit. `cargo check` writes the new version into `Cargo.lock`:

   ```sh
   cargo check
   cargo test --locked
   git add Cargo.toml Cargo.lock news src/news/words.rs docs/release-notes
   git commit -m "release: vX.Y.Z"
   ```

Apple allows only numbers and periods in the two version keys of `Info.plist`. For `1.1.0-pre.3` both `CFBundleShortVersionString` and `CFBundleVersion` are `1.1.0`, and the Finder shows the test build as 1.1.0. The About window, the file names, `update.json` and the download URL keep the full version, and the updater compares the version compiled into the binary.

## Tagging

```sh
git tag -a vX.Y.Z -m "FerrisPass X.Y.Z"
git push origin master
git push origin vX.Y.Z
```

The `v` matters: `release.yml` starts for `tags: ['v*']`. Push the branch as well, or the release is built from a commit that is on no branch on GitHub.

The tag starts the workflow, which publishes a pre-release. It takes between 10 and 25 minutes once GitHub has a free Mac for it, and `gh run watch` follows it.

## Going live

A tag alone never reaches installed apps. The workflow publishes every version as a GitHub pre-release. The updater in the app asks `releases/latest` for its manifest, and there GitHub gives out the newest release without the pre-release flag.

After the run, check the release page:

- The release is marked Pre-release. It has the disk image, the archive of the app, the archive of the command line tool and `update.json`, a `.minisig` file for each of these four, and `SHA256SUMS`.
- The note written by hand, if there is one, is above the generated list.
- The release `pre-release-channel` is still a pre-release and has `update.json` and `update.json.minisig` of the highest version released so far. That is this one, unless a higher one is already out, which the run reports in a notice.

Then download the disk image, open the app from it and try it. When all is well, ship the version to everyone:

```sh
gh release edit vX.Y.Z --prerelease=false --latest
```

**Never do this for a tag with a hyphen** (`v1.1.0-pre.3`). Those are test builds, and they stay pre-releases. The order of versions is a second safeguard: `1.0.x < 1.1.0-pre.N < 1.1.0`. Somebody with a test build is never offered a 1.0.x as an update, and is offered the release once it is live.

A release candidate has its final version number, without a suffix, and stays a pre-release while the test group uses it. It goes live with the same `gh release edit` on the same release. Nothing is built again.

### Test builds

Make each test build on a branch of its own that starts from `master`, such as `test/1.1.0`. CI runs for every push to a branch with `test/` in front.

1. Set the version in `Cargo.toml` to `X.Y.Z-pre.N` and run `cargo check`, which updates `Cargo.lock`.
2. Write a short note, `docs/release-notes/vX.Y.Z-pre.N.md`. [The README there](release-notes/README.md#a-test-build) says what goes into it. A test build needs no file in `news/`.
3. Commit all three:

   ```sh
   git add Cargo.toml Cargo.lock docs/release-notes
   git commit -m "release: vX.Y.Z-pre.N"
   ```

4. Check that this commit has the current workflow. If this prints nothing, stop and merge `master` into the branch first:

   ```sh
   git show HEAD:.github/workflows/release.yml | grep -q 'prerelease: true' && echo ok
   ```

5. Tag and push:

   ```sh
   git tag -a vX.Y.Z-pre.N -m "FerrisPass X.Y.Z-pre.N"
   git push origin test/X.Y.Z
   git push origin vX.Y.Z-pre.N
   ```

Testers install them from the release page. They are never marked latest.

### Tags on older commits

GitHub runs `release.yml` from the tagged commit, not from `master`. A commit from before the pre-release step has a workflow that publishes a full release and makes it latest at once, and a test build tagged there would be offered to every installed app. So check the commit before you tag it, as in step 4 above. A manual run takes its workflow from the ref it is started on. Start it from `master`, as `gh workflow run release.yml -f tag=vX.Y.Z` does, never with an old tag as `--ref`.

### The pre-release channel

`pre-release-channel` is a permanent release that holds `update.json` and `update.json.minisig` of the highest version, test builds included. No version of the app reads it yet: every build asks `releases/latest`. It is there so that a later test build can find the next one automatically.

After publishing, a separate job runs `scripts/update-channel.sh`. It looks at all published `v*` releases that have both files, finds the highest version and copies its two files into the channel. The channel only moves forward: a 1.0.x tagged after a test build of 1.1.0 leaves the test build's manifest in place, and the run says so in a notice. `scripts/semver-compare.py` compares the versions, because `sort -V` would put `1.1.0-pre.3` above `1.1.0`. The tag of the channel has no `v`, so it never starts the workflow.

The release has to exist, as a pre-release, before the first tag that runs this workflow. In a new repository, create it once:

```sh
gh release create pre-release-channel --prerelease \
    --title "Pre-release channel" \
    --notes "Holds the update manifest of the highest version released so far. Do not delete."
```

It must stay a pre-release. As a full release it could become latest and offer test builds to every installed app.

The job fails, and leaves the channel alone, when

- `pre-release-channel` is missing or is not a pre-release,
- it holds any file but those two, or a manifest without its signature that is above every release,
- a manifest or a version cannot be read, or the manifest of a release names another version than its tag.

A file that has not finished uploading counts as missing, in the channel and in the releases. A `v*` release whose tag is not a version is skipped with a warning. If `pre-release-channel` was missing, create it and run the failed channel job again. The release itself is already published as a pre-release and is not touched again.

Every run looks at all releases, so a later run repairs what an earlier one left behind: a waiting job that a newer run canceled, a release that was built and signed again, or an interrupted upload. Only one of these jobs runs at a time. `gh release upload --clobber` deletes the old files before it uploads the new ones, so after an interrupted upload the channel is empty or holds one of the two.

You can run the same script by hand, with `gh` logged in to an account that can edit releases:

```sh
scripts/update-channel.sh elias-tilegant/ferrispass
```

It never moves the channel back. To withdraw a test build, first remove both files from its release, or delete the release, so that no later run moves the channel forward to it again. Then copy the older files over by hand:

```sh
gh release delete-asset vX.Y.Z-pre.N update.json
gh release delete-asset vX.Y.Z-pre.N update.json.minisig
gh release download vX.Y.Z --pattern 'update.json*' --dir channel
gh release upload pre-release-channel channel/update.json channel/update.json.minisig --clobber
```

### Two things to keep in mind

- If you run the workflow again for a version that is already live, it sets the pre-release flag again and the version is no longer latest. Mark it latest again afterwards.
- Immutable releases have to stay off for this repository (Settings, General, Releases). The workflow creates the pre-release first and uploads the files to it afterwards, and it rewrites the channel on every tag. An immutable release allows neither.

## What the workflow does

`release.yml` has separate jobs for the build, the notes, the signatures, the release page and the channel. Only the signing job gets the private key for updates.

The build job runs `scripts/build-mac.sh`:

1. Fetch the crates, then `cargo build --release --target aarch64-apple-darwin` without a network.
2. Compile `bundle/icon/AppIcon.icon` into `Assets.car` with `actool`.
3. Put the `.app` together and fill in `Info.plist`.
4. Sign it with the Developer ID and Hardened Runtime.
5. Build the disk image with `create-dmg`, or with `hdiutil` if that is not installed.
6. Sign the disk image.
7. Send it to Apple with `xcrun notarytool submit --wait`.
8. Staple the notarization ticket to it.
9. Pack the app (`FerrisPass-X.Y.Z-arm64.app.tar.gz`) and the command line tool (`FerrisPass-CLI-X.Y.Z-aarch64-apple-darwin.tar.gz`), and write an unsigned `update.json` with the size of the app's archive and the text from `news/`.

The signing job puts the notes into the manifest and refuses more than 128 KiB of them. It checks that the disk image has a valid ticket and that version, URL and size in the manifest are those of the app's archive. Then it signs both archives, the complete manifest and the disk image, and writes `SHA256SUMS`. After that `softprops/action-gh-release@v2` publishes the pre-release, and the channel job runs.

Of the 8 to 12 minutes, compiling takes 3 to 7 and Apple's queue 1 to 5.

The updater reads neither `SHA256SUMS` nor the signature of the disk image. They are for people who download the disk image by hand and want to check it. For that, put `SHA256SUMS` and the `.minisig` file of the disk image into the same folder and run the commands there. The last one needs `brew install minisign`.

```sh
curl -fsSLO https://raw.githubusercontent.com/elias-tilegant/ferrispass/master/bundle/minisign-pub.txt
shasum -a 256 -c SHA256SUMS --ignore-missing
minisign -V -p minisign-pub.txt -m FerrisPass-X.Y.Z-arm64.dmg
```

## When a run fails

**The build stops early.** A release without a file in `news/` stops before anything is compiled. The script also stops when the icon folder is missing, when `actool` is older than 26, when it writes no `Assets.car` or one with the icon in a single appearance, and when `jq` is missing.

**"MINISIGN_PRIVATE_KEY secret is malformed"**, or **"base64 conversion failed - was an actual secret key given?"** The secret `MINISIGN_PRIVATE_KEY` is not complete. In the first case the line `untrusted comment:` at the top is missing, in the second the line below it was cut off. Copy the whole file, update the secret, and choose Actions → failed run → "Re-run failed jobs".

```sh
pbcopy < ~/.ferrispass/minisign.key
```

**"errSecInternalComponent" while signing** (steps 4 and 6). The certificate was imported, but its keychain is locked or the private key is missing. Check on your Mac that `security find-identity -v -p codesigning | grep "Developer ID Application"` shows the certificate. If it shows nothing, export the .p12 from Keychain Access again **with the private key**: Command-click both items before you export.

**Apple rejects the notarization** (step 7). `xcrun notarytool` returns the status `Invalid`. Read the log:

```sh
xcrun notarytool log <submission-id> --keychain-profile ferrispass-notarize
```

The usual causes are a binary that was signed with the wrong certificate, a helper program in the bundle that is not signed, or a missing Hardened Runtime. The script always passes `--options runtime`.

**"permission denied" when the release is created.** The workflow needs `contents: write`. Check that the `permissions:` block of the job `release` in `release.yml` still has it.

**An upload fails.** The pre-release is already visible then, with some files missing. No installed app is offered it, but testers could see it. Run the failed publish job again, which uploads the files again, and check the release page before you send anyone there. If a file is missing before the upload, the job stops and creates no release.

**The channel job fails.** See [The pre-release channel](#the-pre-release-channel).

## Repairing a bad release

If the workflow failed before it created the release, there is nothing to clean up. If the cause is outside the repository, such as a secret, fix it and run the failed job again. If you have to change a file, commit the change, delete the tag and set it again:

```sh
git tag -d vX.Y.Z
git push --delete origin vX.Y.Z
git tag -a vX.Y.Z -m "FerrisPass X.Y.Z"
git push origin master
git push origin vX.Y.Z
```

Do not do that once anybody has installed `X.Y.Z`. With one name on two commits, nobody can tell later which code a version had.

If the release is out and the build is bad, leave the tag where it is and ship a patch. Go through this page again from [Raising the version](#raising-the-version), with the next patch number and a file in `news/` like every release. Installed apps see it the next time they check for an update, once it is marked latest.

## The update key

Every update and its manifest are signed with [minisign](https://jedisct1.github.io/minisign/). The manifest names the version, the URL, the size and the signature of the archive, and the app installs an update only when all of them are right. The code is in `src/update/`. The public key is `bundle/minisign-pub.txt`, which is compiled into every build.

The private key, `~/.ferrispass/minisign.key`, **cannot be replaced**. An installed app only trusts the key it was built with. If you lose the private key, everybody has to install FerrisPass again by hand.

Keep at least two encrypted copies in different places, each with the passphrase:

- in a password manager, as a secure note
- on an encrypted external drive, with the passphrase in a separate file

Change the key **only** when there is evidence that somebody else has it. No app that was installed before the change accepts another update.

## Building on your own Mac

`scripts/build-mac.sh` makes a full release build. `scripts/build-mac.sh --skip-notarize` makes one without waiting for Apple.

You need, once:

- the full Xcode 26 or newer, selected with `xcode-select`. The Command Line Tools alone have no `actool`, which compiles the app icon. `python3` comes with Xcode.
- a `Developer ID Application` certificate in the keychain (Xcode → Settings → Accounts → Manage Certificates)
- `jq`, which comes with macOS
- the credentials for notarization, as a keychain profile named `ferrispass-notarize`:

  ```sh
  xcrun notarytool store-credentials "ferrispass-notarize" \
      --apple-id <your-apple-id> --team-id <your-team-id> \
      --password <app-specific-password>
  ```

- `create-dmg`, if you want the nicer window of the disk image: `brew install create-dmg`
- `minisign` and the [update key](#the-update-key), if the build is to be signed for updates. The script signs a notarized build when it finds both.

The result is `dist/FerrisPass-X.Y.Z-arm64.dmg`. With `--skip-notarize` it is signed but not notarized, and Gatekeeper warns when you open it. That is enough to check that the app starts and has its icon.

Before cargo builds anything, `scripts/library-list.py` lists the Rust libraries in the release with the texts of their licenses, for the About window. It stops the build when it finds no text for a license or cannot read what a crate says about it. If a crate ships no text for the MIT or the Apache license, the script uses our copy, and the log has a line for each such crate. If a new one appears there, look into the crate: it may have a license that the script does not find.

After cargo, the script stops if a binary it copied is not the one cargo left in `${CARGO_TARGET_DIR:-target}/aarch64-apple-darwin/release`. It also stops if the dep-info file next to it (`ferrispass.d`, `ferrispass-cli.d`) is missing, names no file in this checkout, or names a file that is gone or newer than the binary. That file lists what cargo compiled into the binary, so a change to a test module alone does not stop the build.

`--skip-notarize` leaves out notarization, stapling and the final Gatekeeper check. It still makes the files for an update: both archives and an unsigned `update.json`, which the app rejects. It never signs them, even with a key in `~/.ferrispass/`, because installed apps accept a signed manifest, and there should only be one for a build that Apple has checked. For the same reason `scripts/build-mac.sh --sign-update` signs only when `xcrun stapler validate` passes on the disk image.

To try the signing on a build that is not notarized, use a throwaway key, never the real one, and set `FERRISPASS_ALLOW_UNSTAPLED=1`. The script refuses that unless `MINISIGN_KEY` names a key other than `~/.ferrispass/minisign.key`. The first command makes a throwaway key without a passphrase:

```sh
minisign -G -W -p /tmp/test.pub -s /tmp/test.key
FERRISPASS_ALLOW_UNSTAPLED=1 MINISIGN_KEY=/tmp/test.key scripts/build-mac.sh --sign-update
```

This ends with an error, as it should: the result is checked against the real public key in `bundle/minisign-pub.txt`, so nothing signed with a throwaway key passes for a release. Delete `dist/` afterwards.

### Publishing without GitHub Actions

If you do not want to give GitHub your keys, leave out the [secrets](#secrets-on-github). The workflow then fails after a tag and publishes nothing. After `scripts/build-mac.sh` has built, notarized and signed everything on your Mac, publish it yourself. This needs the tag on GitHub and a note:

```sh
gh release create vX.Y.Z --verify-tag --prerelease --notes-file docs/release-notes/vX.Y.Z.md \
    dist/*.dmg dist/*.tar.gz dist/*.minisig dist/update.json dist/SHA256SUMS
scripts/update-channel.sh <owner>/<repository>
```

Such an `update.json` has the text from `news/` but not the release notes, because only the workflow adds those. FerrisPass 0.9 then shows no notes before the update. Version 1.0 and later show the text from `news/`.

## Secrets on GitHub

`release.yml` needs these secrets in the repository (Settings → Secrets and variables → Actions):

| Secret | Where it comes from |
|---|---|
| `APPLE_CERT_BASE64` | `base64 < cert.p12 \| pbcopy`, after you exported the Developer ID certificate from Keychain Access |
| `APPLE_CERT_PASSWORD` | the password you set for the .p12 |
| `APPLE_ID` | the email address of the Apple Account used for notarization |
| `APPLE_TEAM_ID` | the Team ID, ten characters |
| `APPLE_NOTARIZE_PASSWORD` | an app-specific password from [account.apple.com](https://account.apple.com) |
| `MINISIGN_PRIVATE_KEY` | all of `~/.ferrispass/minisign.key`, **both lines**, with `untrusted comment:` |
| `MINISIGN_PASSWORD` | the passphrase you typed for `scripts/setup-minisign.sh` |

## Building a fork

A fork that ships its own builds has to change these:

- `TEAM_ID` and `SIGNING_IDENTITY` at the top of `scripts/build-mac.sh`
- the bundle id: `CFBundleIdentifier` in `bundle/macos/Info.plist`, and `BUNDLE_ID` in the script, which only prints it
- the address of the releases, in `scripts/build-mac.sh` (it is there twice) and in `src/update/mod.rs` (`UPDATE_ENDPOINT` and `UPDATE_SIGNATURE_ENDPOINT`)
- the links to the repository, in `cliff.toml`, `src/about/mod.rs` and `src/ui/windows/news.rs`
- the update key: delete `bundle/minisign-pub.txt` and run `scripts/setup-minisign.sh`, which makes a new pair of keys and puts the public one there

The app of one fork does not accept updates signed by another.

To sign in to Microsoft with an app registration of your own, build with `FERRISPASS_CLIENT_ID=<guid>` in the environment.
