# Contributing

FerrisPass is a Rust app for macOS, built with GPUI. [docs/architecture.md](docs/architecture.md) shows where things are in the code. For a bug or an idea, [open an issue](https://github.com/elias-tilegant/ferrispass/issues/new). If it is a security problem, [report it in private](SECURITY.md) instead.

## Setting up

You need a Mac with Apple silicon and macOS 26 or later, an up-to-date stable Rust with `rustfmt` and `clippy`, and the full Xcode 26 or newer, selected with `xcode-select`. The Command Line Tools alone have no Metal compiler, which GPUI needs. If Xcode says that its Metal toolchain is missing, `xcodebuild -downloadComponent MetalToolchain` installs it.

If FerrisPass is installed on your Mac, quit it first. The one you build uses the same settings and the same list of vaults, in `~/Library/Application Support/ferrispass`. Try things out with a test vault and not with your own. These commands download the crates, make a test vault with a master password you choose, and start FerrisPass:

```sh
scripts/fetch-crates.sh
cargo run --example make_test_vault -- /tmp/test.kdbx
cargo run --bin ferrispass
```

Two more examples help while you work. `cargo run --example design_gallery` shows every component in all its states, and [the page about the interface](docs/how-it-works/interface.md#the-design-gallery) has its keys and says how to save the pages as pictures. `cargo run --example dump_xml -- /tmp/test.kdbx` prints what is inside a vault, passwords included, and shows the master password while you type it.

FerrisPass is only tested on macOS. The code has stand-ins for the macOS parts, but nothing checks that it builds or runs elsewhere.

## Testing

```sh
scripts/check.sh
```

This runs the steps that GitHub runs on every pull request: formatting, clippy, all tests, a build without a network, the search for long dashes and a look for known vulnerabilities. The last one needs `cargo-audit` and is skipped without it. The first run builds everything and takes a while. `scripts/check.sh --quick` leaves out what has to be built, and `scripts/check.sh clippy test` runs only the steps you name.

The script also needs `python3`, which comes with Xcode, and `jq`, which comes with macOS.

Unit tests use their own folder and stand-ins for the clipboard, the keyboard and other programs. If your change can be seen on the screen, try it by hand as well.

Some tests compare a file in the repository with a newly generated one. If your change is meant to alter it, generate the file again and look at the diff. After a change to `design/tokens.json`:

```sh
FP_UPDATE_GOLDEN=1 cargo test golden
```

After a new or changed shortcut:

```sh
UPDATE_KEYMAP_SNAPSHOT=1 cargo test --test keymap
```

## Rules in the code

- All text in the app is in `locales/`, in English and German, or in [`news/`](news/README.md) if it is about a version. If you do not speak German, say so in the pull request. The command line tool is English only.
- New `unsafe` code goes into its own file in `src/platform/` and into the list in `tests/architecture.rs`.
- Write plain hyphens. CI rejects em and en dashes in files and in commit messages.
- A change to `ferrispass-cli` must not break scripts that rely on [its documented behavior](docs/cli.md).

## Sending a change

Send a pull request against `master` that is about one thing. Say what changes for somebody who uses the app, and how you tried it. A bug fix should come with a test that fails without it.

Start commit subjects with `feat:`, `fix:`, `docs:` or another prefix from [the release process](docs/release-process.md#commit-messages), because the release notes are generated from them.

Much of FerrisPass is written with AI coding agents, and [AGENTS.md](AGENTS.md) has a few notes for them. Changes made with such tools are welcome under the same conditions as any other. You have to understand what you send and try it yourself.

Contributions are licensed under [GPL-3.0-or-later](LICENSE), like the rest of the project.

## Forks

A fork that ships its own builds needs its own Apple team, update key and update address. [The release process](docs/release-process.md#building-a-fork) lists what to change.
