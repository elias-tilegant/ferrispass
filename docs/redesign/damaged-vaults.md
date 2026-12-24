# Damaged vault files

Version 0.9.6 opens, merges and saves a damaged vault file, or one somebody has changed on purpose, without quitting over it. That fix is part of the redesign now, and what the redesign has added since keeps the same promises. [SECURITY.md](../../SECURITY.md#damaged-and-hostile-vault-files) says what they are.

The rules for new code that reads a vault:

- **Nothing a file can contain ends the app.** In the release build a panic is the end of the program, and so is memory that runs out. No `unwrap` on something a file says, no recursion deeper than the 126 groups a vault can have, no sum or date without a check.
- **A frame or a key press costs only so much.** A file of a few megabytes can hold a text of a hundred million letters, a hundred thousand fields in one entry or as many groups. A window draws the start of a text and the first rows of a list. A sort looks at each title once.
- **What went wrong is said as it is.** A wrong password, a damaged file and a file with too much in it are three different things. An error quotes nothing from inside a file: it can end up in a log.

## What to use

| For | Use |
|---|---|
| a name, a user, an address or a field in one line | `line` or, for several with something between them, `joined` in `src/ui/shown.rs` |
| notes that can be scrolled | `paragraphs` in the same file |
| a list that is drawn as a whole | `MOST_ROWS` in the same file and `rows_left_out` in `src/ui/widgets/atoms.rs`; better a list that draws only the rows in view |
| finding an entry or its kind in a text | `search::start_of`, for the tags `search::start_of_tags`, and for the extra fields `kinds::unprotected_fields` |
| saying that a text is exactly another one | `search::whole`: a text or a field that was cut is never the same as anything |
| an address on the screen | `without_password` in `src/ui/ds/components/field_card.rs` |
| what kind of address it is, and its host | `start_of_address` in the same file. It is not for the screen: with the end of the host in it, it has the password too |
| a secret that shows | `line_of_a_secret` in `src/ui/shown.rs`, which leaves no copy behind |
| sorting by title | `sort_by_cached_key` with `search::by_title` |
| an icon from a vault | `src/custom_icon.rs`, which draws every icon again as a small picture |
| why a file did not open, in English | `keepass::repository::open_error_text` |
| why a file did not open, for the window | `UnlockFailure` |
| why a save did not work | `SaveTrouble` and the sentences in `src/ui/vm/save.rs` |

An address is cut before a password in it is taken out, because it can be long. When the start that is kept ends where a password could stand, nothing after the scheme is shown.

## What changed on the way into the redesign

- A vault that holds more than FerrisPass could open again was tried again every few minutes, for good. Now the text says what to do. A file another program has written with too much in it, or with folders nested too deep, counted as damaged and has a sentence of its own now.
- A damaged file in the cloud was called one with a different master password. The command line and the reason below "Not saved" could quote a text from inside a damaged file.
- Search, the kinds of entries and quick access went over the whole of every text with every key. Quick access copied all of an entry for each row and drew it whole.
- Saving an edit compared every tag and every extra field with all others.
- The page "Security" copied the title of an entry once for each entry with the same password.
- The editor of the old window opens an entry with up to 1,000 tags, 1,000 extra fields and 1 MB of text. With more it says so and stays closed, and nothing else about the entry changes. `OpenedEntry::is_too_much_to_edit` decides that for any editor. Its questions show the start of the other value.
- The list of deleted groups shows the first 5,000, and a revealed secret in the new look shows its start.

## Tests

`src/keepass/damaged_files.rs` changes vaults at random, seals them again and opens them. Then it merges each with another version, as a sync does and as a save over a file another program has changed does, edits an entry that was changed elsewhere too, builds quick access, the page "Security" and the page about somebody who leaves, and saves. A failure names the seed that brings it back:

```sh
FERRISPASS_RANDOM_SEED=1 FERRISPASS_RANDOM_CASES=5000 FERRISPASS_RANDOM_THREADS=2 \
  cargo test --lib -- --nocapture no_vault_ends_the_app a_value_nobody_touched
```

## What is left

- The windows themselves are not drawn by the random test. On a device: open a vault with an entry that has a title and notes of several megabytes, scroll the list, open quick access and type.
- A merge compares both sides on the main thread. With a hundred thousand entries that takes a moment, once for each merge.
- While the editor is open, the entry can grow elsewhere. Taking the other value over puts it into the editor whole, however long it is.
