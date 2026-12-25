# What FerrisPass says about its versions

One file for each version, with English and German side by side. The app has all of them inside and shows them on the page "New in version 1.0". The release build also puts the last twelve into the signed `update.json`, so that an installed app can say what an update brings before it is installed. Of the versions before those it takes only `security` and `to_do`, so whoever is far behind still hears of them. It stops if that is more than an installed app reads.

This is not the list of changes. That one is on GitHub, see [the release notes](../docs/release-notes/README.md). Here is what somebody has to know who only wants to go on working, and nothing generated.

## When

Before the version in `Cargo.toml` is raised to a release, in the same pull request. Without words the test `a_release_has_its_words` fails and the release build stops: they are part of the app and cannot be added after the tag. A test build, a version with a hyphen, may be without. It then greets nobody. Words for a version that is still to come can be written early.

A new file also goes into `INSIDE` in `src/news/words.rs`. The `date` is the day of the tag. The version that is being made may leave it out, because its own page does not show one. Add it with the next version, which lists this one among the earlier updates.

## What a file can have

| Field | What it is |
|---|---|
| `version` | `1.0.2`, never a test build |
| `date` | `2027-02-12` |
| `headline` | the version in a few words, for the list of earlier updates |
| `sentence` | stands under the title. Without one it is a small version, and the page says "Ferris has swept up. There is nothing for you to do." |
| `from_0_9` | `sentence`, `security` and `to_do` only for whoever comes from 0.9, which did not write down which version it was. Only 1.0.0 needs it |
| `security` | a security hole it closes: `title` and `text`, and `still_open` for whoever has not installed it yet. With this field the update is called a security update |
| `to_do` | what is left to do, sentence by sentence. The same sentence in two versions is shown once |
| `changed` | what works differently: `text`, and `keys` such as `cmd-shift-c` in front of it |
| `things` | at most two worth a picture: `name`, `text` and `id`, which is `quick_access` or `security` |
| `rows` | everything else, at most six: `label`, `text`, and `open` for a button, which is `emergency_sheet` or `text_size` |
| `only_for` | in `things`, `rows` or `changed`, for whom it is true: `english`, `german`, and `trash`, `earlier_versions`, `master_password`, `sap`, `sharepoint` for a vault that is open. All of them have to hold, and for the same vault |

An installed app leaves out what it cannot read, and a row with a condition it does not know. So a later version can add a field.

## How to write

- One sentence for each thing, two at most, in the present. It is about the person and not about the code.
- It holds for everybody who reads it. If it does not, the row gets a condition or goes.
- The `text` of a row is understood without its `label`: the list of earlier updates shows it alone.
- What works differently is never put among what is new. A new word for an old thing is said.
- A version that repairs a loss is not a small one, even if it repairs three lines. It gets a `sentence` that says so, and a `to_do`.
- If somebody has to update other Macs too, that is a `to_do`. "Versions before 1.0.1", not "older versions": the reader has to be able to check which one the other Mac has.
- About a security hole: what could happen, and what could not. "Security improvements" is not a sentence.
- A place in the app is named only if one can go there.
- No customers, no company and no team, unless a condition says that the vault has them.

## Before 1.0

The row "Two Macs" in `1.0.0.json` describes work on another branch. If that is not in 1.0, the row goes.
