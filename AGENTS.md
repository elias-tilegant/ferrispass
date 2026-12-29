# Notes for coding agents

[CONTRIBUTING.md](CONTRIBUTING.md) has the setup, the tests and the rules for a change, and [docs/architecture.md](docs/architecture.md) says where each kind of change goes. Both apply here too. This page only has what is easily missed.

## Stay away from real vaults

- Work with a vault made for the purpose: `cargo run --example make_test_vault -- /tmp/test.kdbx`. It asks for a password or reads it from file descriptor 3. Do not open, copy or list the vaults of the person you work for.
- A development build uses the settings and the vault list of an installed FerrisPass. Build it first, then start it with a home folder of its own: `HOME=$(mktemp -d) target/debug/ferrispass`.
- Never run `scripts/setup-minisign.sh` and never change `bundle/minisign-pub.txt`. With another key, every installed copy would refuse its updates.
- Keep passwords, keys, user names and addresses out of logs, errors and assertion messages. The output of the tests is public.

## Check as you go

- Start with the tests next to your change: `cargo test --locked --lib -- <module>`. Before you call it done, run `scripts/check.sh`. It has the same steps as GitHub.
- If the change can be seen, [look at it](.agents/skills/look-at-a-change/SKILL.md) in both languages, both text sizes, light and dark. No screen is needed for most of it.
- `cargo test --locked --test architecture` knows the few places that may use `unsafe`, type, copy, lock or ask for Touch ID. If it fails, read the comment above the test. A new place on one of its lists is for a person to decide, so say why it is needed and do not add it just to make the test pass.
- GPUI and its components change quickly. Look a method up in the source of the version in `Cargo.lock` before you use it.

## Easy to get wrong

- Every entry keeps its earlier versions. Archive the old state with `src/keepass/history.rs` before you change one. The method of the library would drop the wrong version.
- `services::lock::lock_all` is the only way to lock.
- `src/ui/ds/tokens/generated.rs` and `assets/theme/ferrispass.theme.json` are generated from `design/tokens.json`.
- Text in the app needs English and German in the same change, with the words from `design/glossary.toml`. The German says "du".
- Write plain hyphens, in commit messages as well.

## Leave the sending to a person

Open an issue or a pull request, or comment on one, only when the person you work for asks for it. They should have read the change and tried it first.
