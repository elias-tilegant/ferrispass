# What FerrisPass says about its versions

Each release has one JSON file here, named after the version without a `v`, such as `1.0.2.json`, with English and German side by side. All of these files are built into the app, which shows them on the page "New in version 1.0". The release build also puts the last twelve into the signed `update.json`, so that an installed app can say what an update brings before you install it. From older versions it takes only `security` and `to_do`, so that people who are far behind still see those. The build stops if all this is more than an installed app reads, which is 60 versions or 64 KiB.

This is not the list of changes. That one is on GitHub, see [the release notes](../docs/release-notes/README.md). A file here says only what people need to know to keep using the app, and all of it is written by hand.

## When to write a file

Write the file in the same pull request that raises the version in `Cargo.toml` to a release, or earlier. Without it the test `a_release_has_its_words` fails and the release build stops. The words are part of the app and cannot be added after the tag. A test build, which is a version with a hyphen, does not need a file, and then the app says nothing after the update.

Add the new file to `INSIDE` in `src/news/words.rs` as well. The `date` is the day of the tag. You can leave it out for the version you are making, because its own page shows no date. Add it with the next version, which lists this one among the earlier updates.

## What a file can contain

```json
{
  "version": "1.0.2",
  "headline": {
    "en": "Attached files open faster",
    "de": "Angehängte Dateien öffnen schneller"
  },
  "rows": [
    {
      "label": { "en": "Files", "de": "Dateien" },
      "text": {
        "en": "Large files open without a pause.",
        "de": "Große Dateien öffnen ohne Pause."
      }
    }
  ]
}
```

Only `version` is required. [1.0.0.json](1.0.0.json) has almost every field.

| Field | What it is |
|---|---|
| `version` | the version as a string, never a test build |
| `date` | the day as a string, such as `2027-02-12` |
| `headline` | text: the version in a few words, for the list of earlier updates |
| `sentence` | text that is shown under the title. Without one it is a small version, and the page says "Ferris has swept up. There is nothing for you to do." |
| `from_0_9` | an object with `sentence`, `security` and `to_do`, only for people who come from 0.9, which did not record its own version. Only 1.0.0 needs it |
| `security` | an object about a vulnerability this version fixes: `title`, `text`, and `still_open` for people who have not installed it yet. With this field the update is called a security update |
| `to_do` | a list of text: what the user still has to do, one sentence each. The same sentence in two versions is shown once |
| `changed` | a list of what works differently: `text`, and `keys` such as `cmd-shift-c`, which are shown before it |
| `things` | a list of at most two things worth a picture: `name`, `text` and `id`, which is `quick_access` or `security` |
| `rows` | a list of everything else, at most six: `label`, `text`, and `open` for a button, which is `emergency_sheet` or `text_size` |
| `only_for` | in `things`, `rows` or `changed`, a list of conditions: `english`, `german`, and for an open vault `trash`, `earlier_versions`, `master_password`, `sap`, `sharepoint`. All of them have to be true, and for the same vault |

Text that people read is an object with `en` and `de`, or with only one of them if `only_for` names that language. It can have 400 characters, and a `headline`, `title`, `name` or `label` 80.

An installed app leaves out what it cannot read, and a row with a condition it does not know. So a later version can add a field.

## How to write

- Write one sentence for each thing, two at most, in the present tense. Write about what the user sees, not about the code.
- A sentence has to be true for everybody who reads it. If it is not, add a condition or leave it out.
- The `text` of a row has to make sense without its `label`, because the list of earlier updates shows it alone.
- Do not list something as new if it only works differently now. If an old thing has a new name, say so.
- A version that fixes data loss is not a small one, even if the fix is three lines. It gets a `sentence` that says so, and a `to_do`.
- If users have to update their other Macs too, that is a `to_do`. Write "Versions before 1.0.1" and not "older versions", so that they can check which one the other Mac has.
- If a version fixes a vulnerability, say what could happen and what could not. "Security improvements" tells nobody anything.
- Name a page or a button only if the reader can get to it.
- Do not write as if the reader had customers, a company or a team, unless a condition such as `sap` or `sharepoint` limits the sentence to such vaults.
