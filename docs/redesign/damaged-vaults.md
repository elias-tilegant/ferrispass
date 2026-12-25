# Damaged vault files

Version 0.9.6 opens, merges and saves a damaged vault file, or one somebody has changed on purpose, without quitting over it. That fix is part of the redesign now, and what the redesign has added since keeps the same promises. [SECURITY.md](../../SECURITY.md#damaged-and-hostile-vault-files) says what they are.

The rules for new code that reads a vault:

- **Nothing a file can contain ends the app.** In the release build a panic is the end of the program, and so is memory that runs out. No `unwrap` on something a file says, no recursion deeper than the 126 groups a vault can have, no sum or date without a check.
- **A frame or a key press costs only so much.** A file of a few megabytes can hold a text of a hundred million letters, a hundred thousand fields in one entry or as many groups. A window draws the start of a text and the first rows of a list. A sort looks at each title once.
- **What was worked out once is kept for as long as it is true.** The model of the main window builds the sidebar, the list and the page when what they are made from has changed, and not with each frame. What is kept belongs to one state of the vault and goes with it, never after a time.
- **What went wrong is said as it is.** A wrong password, a damaged file and a file with too much in it are three different things. An error quotes nothing from inside a file: it can end up in a log.

## What to use

| For | Use |
|---|---|
| a name, a user, an address or a field in one line | `line` or, for several with something between them, `joined` in `src/ui/shown.rs` |
| notes that can be scrolled | `paragraphs` in the same file |
| a list that can be long in an honest vault: entries, folders, tags | one that draws only the rows in view: `v_virtual_list`, or `rows_to_draw` in `src/ui/ds/components/main_window/in_view.rs` where the rows stand between other things. A list that got shorter is still scrolled to where it was, so stop at its end before you ask which rows are in view. `places_to_draw` beside it does that for the sidebar |
| a list that is drawn as a whole | `MOST_ROWS` in `src/ui/shown.rs` and a line that says how many are left out, such as `rows_left_out` in `src/ui/widgets/atoms.rs` |
| finding an entry or its kind in a text | `start_of` in `src/domain/looked_at.rs`, and `start_of_tags` for the tags |
| the value of an extra field with a certain name | `field` and `said` in the same file. The kinds, the question before a production system and the launch all use them. A sign-in that read more than the question would go where nobody was asked about, so `Logon::read` refuses a value that goes on |
| a search with every key | `VaultDocument::search_texts`, which the document keeps until something in it changes |
| many entries by their ids | `AppState::entries_by_key`; `entry_in` goes through the vault for each |
| what the main window shows of an entry | the functions in `src/ui/vm/main/names.rs`. A value of more than 100,000 bytes and an address of more than 10,000 are hidden there like a password, because only the whole of it says that it is no secret |
| the name of a field, a folder, a tag or an entry | `names::some_name` and a word for when it gives nothing, such as "Untitled field". Lines, places, chips and buttons in `src/ui/ds/components` panic without a name, also in the release build |
| saying that a text is exactly another one | `whole` in `src/domain/looked_at.rs`: a text or a field that was cut is never the same as anything |
| an address on the screen | `without_password` in `src/ui/ds/components/field_card.rs` |
| an address the browser opens | `web_url` in `src/ui/vm/panel.rs`. It is written as `website` in `src/domain/web_address.rs` has read it, never as somebody typed it: macOS reads some addresses in another way and would open another host than the one on the screen |
| what kind of address it is, and its host | `website` in `src/domain/web_address.rs`, and `read` there for any other address. `parsed` there is for both. They refuse an address that is too long, that has something invisible in it, or that has a space in a login. The host would come from one part of it and the browser would go by another, or nobody would see it, so such an address has no host on the screen and is not opened |
| a sign nobody sees | `shows_nothing` in `src/domain/unseen.rs` for the ends of a text, and `shows_nothing_alone` beside it for the question whether anything in it can be seen. The first leaves the sign that makes a heart red |
| the files of an entry | `VaultDocument::held_files`, which copies a file once however many names it has, and `are_too_large` beside it before anything is copied once for each name. `merge_files` finds them by name and compares two contents once |
| a secret that shows | `line_of_a_secret` in `src/ui/shown.rs`, which leaves no copy behind |
| sorting by title | `sort_by_cached_key` with `search::by_title` |
| an icon from a vault | `src/custom_icon.rs`, which draws every icon again as a small picture |
| why a file did not open, in English | `keepass::repository::open_error_text` |
| why a file did not open, for the window | `UnlockFailure` |
| why a save did not work | `SaveTrouble` and the sentences in `src/ui/vm/save.rs` |

An address is read whole or not at all. What follows the last `@` in front of the path is its host, so the start of one can name another host than the one that opens, or be the start of a password.

A host with a joiner or another sign nobody sees in its own name does not open, although a few real ones have that, such as a heart: what looks like one host could be another.

## What changed on the way into the redesign

- A vault that holds more than FerrisPass could open again was tried again every few minutes, for good. Now the text says what to do. A file another program has written with too much in it, or with folders nested too deep, counted as damaged and has a sentence of its own now.
- A damaged file in the cloud was called one with a different master password. The command line and the reason below "Not saved" could quote a text from inside a damaged file.
- Search, the kinds of entries and quick access went over the whole of every text with every key. Quick access copied all of an entry for each row and drew it whole.
- Saving an edit compared every tag and every extra field with all others.
- The page "Security" copied the title of an entry once for each entry with the same password.
- Both editors open an entry with up to 1,000 tags, 1,000 extra fields, 1,000 files and 1 MB of text. With more the window says so and the editor stays closed, and nothing else about the entry changes. `OpenedEntry::is_too_much_to_edit` decides that. The questions about a field that was changed elsewhere show the start of the other value.
- A vault can have one file under a hundred thousand names. An editor copied it once for each of them, and so does "Duplicate". Now an editor has it once, and an entry whose files have more than 1 GB together, counted once for each name, is neither edited nor copied.
- The browser got an address without `https://` as somebody had typed it. macOS reads `bank.example\@evil.example` as another host than the one the window showed. Now the browser gets what the window has read, and a text like this one is no website. Nor is one with another scheme: the old window took `smb` in `smb://files.example` for the host and sent it the rest. The tests in `web_address.rs` ask two things of every rule for addresses: whether one leads somewhere else, and whether one that opened before still opens.
- The list of deleted groups shows the first 5,000, and a revealed secret in the new look shows its start.

## The main window

The [main window](p2-07d-main-window.md) was made for vaults somebody keeps by hand. What it does now with more:

- The sidebar and the menus draw the rows in view and leave the room of the others empty, from 100 rows on. The keys, dropping an entry on a folder, writing a name and the rings go to any row, seen or not: those a key or a name is on are drawn too, wherever they are. VoiceOver hears which of how many rows one is.
- The page shows the first 1,000 extra fields and 500 systems for each role of a line, and says how many there are besides. It has a row for the first five files, and each press on "7 more files" shows up to 1,000 more. A field that says what the entry is, such as `SAP_SID`, counts wherever it stands. The menu that narrows a list has the first 5,000 tags and says the same. A search finds the others, as long as the tags before them in the entry are no longer than 10,000 bytes together.
- A field without a name, or with nothing in it that shows, is called "Untitled field". Selecting its entry used to end the app.
- An address that is covered has a line that says why.
- Twenty folders called "Customers" hold customers. The ones after are folders like any other.
- The lines of a folder, the way into each network and the place of every folder are worked out once for each state of the vault, in time that grows with the vault and not with its square.

## The first start

The [pages of the start window](start-pages.md) open a file as the main window does, with the same limits and the same sentences: `lock_stage` in `src/ui/windows/start/existing.rs` asks `src/ui/vm/lock.rs`. A damaged file is not a wrong password there either, also beside the main window. Of what is in a vault they show only how much it is. The name of a vault comes from `vault_name` in `src/ui/vm/panel.rs`, and the sentences about files and folders from `src/ui/vm/start.rs`. Both have other words for a name that nobody can see.

## Tests

`src/keepass/damaged_files.rs` changes vaults at random, seals them again and opens them. Then it merges each with another version, as a sync does and as a save over a file another program has changed does, edits an entry that was changed elsewhere too, brings an earlier version back, builds quick access, the page "Security", the page about somebody who leaves and what the new editor asks about each entry, and saves. A failure names the seed that brings it back:

```sh
FERRISPASS_RANDOM_SEED=1 FERRISPASS_RANDOM_CASES=5000 FERRISPASS_RANDOM_THREADS=2 \
  cargo test --lib -- --nocapture no_vault_ends_the_app a_value_nobody_touched
```

`no_vault_ends_the_window` in `src/ui/windows/main/tests/damaged.rs` opens such files in the main window. It goes to every place, down the lists, reveals what is hidden, presses "Save As…" at a file, opens the menus and the earlier versions, searches, looks at "Security", lets a sync bring another damaged version and locks. Each frame is laid out and painted, so it has fewer files; the same three variables run it for longer.

## What is left

- Quick access, the old window and the settings are not drawn by a random test. On a device: open a vault with an entry that has a title and notes of several megabytes, scroll the list, open quick access and type.
- Whatever changes the vault, a star too, makes the main window read all of it again.
- A merge compares both sides on the main thread. With a hundred thousand entries that takes a moment, once for each merge.
- While the editor is open, the entry can grow elsewhere. Taking the other value over puts it into the editor whole, however long it is.
