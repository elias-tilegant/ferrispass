# Release notes

This is about the notes on a release page on GitHub. What the app itself says about a version, on the page "New in version 1.0", is in [`news/`](../../news/README.md).

The notes have two parts:

1. a note written by hand, `docs/release-notes/<tag>.md`, if there is one for the tag (`v1.0.1.md`, `v1.1.0-pre.1.md`)
2. the list that git-cliff makes of the commit subjects since the previous tag, see [commit messages](../release-process.md#commit-messages)

The release workflow puts the note above the list. It reads the note from the tagged commit, so commit the file before you tag. Its name has to match the tag exactly. Without a note the release gets only the list.

A note with the line `<!-- without the list -->` replaces the list and gets a link to all changes at the end. That is for a release with a list so long that nobody would read it, such as 1.0.0 with more than a thousand commits. `scripts/release-notes.sh` puts the parts together. It stops at any other comment in a note, because that could be a typo in this line.

The notes are also in `update.json` and are signed with it, so a typo cannot be fixed after the tag without a new version. FerrisPass 0.9 shows them before an update and knows only simple Markdown: headings, bullet lists, links, bold, italic and code. The signing job refuses notes larger than 128 KiB, and a note should be a small fraction of that.

## A release

Write in English, for the people who use the app and not for developers. The note has three parts:

```markdown
## What you will notice

- At most five points. For every action, the name of its button and its
  shortcut.

## What stays the same

- Vault files, KeePassXC, settings, Touch ID. Say so even when it seems
  obvious; it is the first thing people ask.

## What changes

- Shortcuts and behavior that are different now, and anything the app did
  before and no longer does, one sentence each.
```

The technical list is added automatically, unless the note replaces it.

## A test build

Tags with a suffix (`vX.Y.Z-pre.N`) are for a small test group. Everybody can see them on GitHub, but no installed app offers them as an update. Their note is short and in German, the language of the test group:

```markdown
## Was neu ist

## Was du ausprobieren kannst

## Was noch nicht geht
```
