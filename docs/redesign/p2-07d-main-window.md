# P2.07 d: The new main window

The new main window can be opened: the sidebar, the list and the page of an entry, put together from the [parts](p2-07a-window-parts.md) and the [model](p2-07b-window-model.md), with every key and menu item of its first step. It is off. A release build has the old window whatever anybody sets, and in a debug build without the switch nothing has changed.

Started from `rebuild` at `d2be2e9` on 2026-12-23.

## How to turn it on

```sh
FERRISPASS_NEW_WINDOW=1 cargo run
```

Any value turns it on, and it counts for the whole run. `src/ui/windows/main/switch.rs` is the one place that reads it, `only_a_debug_build_can_open_the_new_window` in `tests/architecture.rs` holds that it stays the one place and stays out of release builds. The window opens the vaults of the app that runs, so try it with a copy of a vault or with a new one.

## How it is put together

```text
AppShell                 the root of the window: dialogs, the old screens, the lock screen
  MainView               the model, the commands, the focus
    SidebarPane          the places and the vaults
    ListPane             search, copy thread, head of the list
    RowsPane             the rows, a virtual list
    PagePane             the entry, or what stands there without one
```

| File in `src/ui/windows/main/` | Has |
|---|---|
| `mod.rs` | `MainView`: what others change (`state_changed`), what is brought up to date (`settle`), what is forgotten with a vault (`forget`), and the focus |
| `commands.rs` | The keys and menu items, on the root of the window |
| `list.rs`, `sidebar.rs`, `entry.rs`, `empty.rs` | One pane each. `empty.rs` has the pages without an entry |
| `copy.rs`, `sign_in.rs` | Copying and showing a value; the main button and what changes an entry |
| `menu.rs` | The two menus: the kinds of the list, and what else can be done with an entry |
| `edit/` | The editor, in the place of the page, see [entry-editor.md](entry-editor.md) |
| `on_screen.rs` | What a press can mean: what the last frame showed, and for how long |
| `title.rs`, `switch.rs` | The title bar that is not drawn, the smallest size, the switch |

`src/ui/legacy/shell/new_window.rs` puts the view into the old window. `MainView` never asks the shell for anything. What it needs of it, the lock, another vault and the dialog that chooses files, comes in as functions when it is made.

### Two selections, one that counts

The old window keeps its selection in `AppState`, and its Auto-Type acts on that one. The new window has a selection of its own in the model. While both exist, the model's is the one people see, so it is the one every command means:

- What the view does itself (copy, show, edit, move, star, delete, take back, duplicate, sign in) takes the entry by its key.
- What the old code still does (type into another window) takes the entry over first: `hand_over` sets the old selection to the entry that is shown, and only then the command goes on. An entry in the trash is not handed over, and the command ends there.
- A request from outside, "Show in FerrisPass" or an entry that was just made, arrives through `take_show_request`, once.

Under a dialog the commands are the old window's again, and its selection is on an entry nobody sees. `src/ui/legacy/shell/commands.rs` puts every command on the root and says for each whether it is about an entry. Those that are end there with a word about the dialog. `no_command_acts_on_an_entry_under_a_dialog` runs whatever command the root has, so a new one has to follow the rule or give a reason in the test.

`every_command_means_the_entry_that_is_shown` runs each command with the focus in five places while the old selection is on another entry.

### A question is about the entry that is shown

"Delete for good?", the question before a production system, an open menu and a copy that waits for the next one-time code are all about one entry. `bring_up_to_date` compares the entry that is shown with the one it saw the last time and drops all four when it is another, whatever brought it there. The two questions also end with another place, kind or search, although that list may show the same entry. An answer names its entry too: a click that was made on one page and arrives on the next does nothing.

### A press means what was on the screen

Every key, menu item and button about an entry has one of three ways in, in `on_screen.rs`: by the entry, by the two large buttons, or by "Take back". The page and the head of the list note with each frame what they showed: which entry of which vault, whether it was in the trash, what the buttons said and did, and whether a question was open. The way in brings the model up to date once and compares. When it is not the same any more, the press does nothing.

What somebody chose by hand takes a press at once. What came there by itself, by a sync or under a dialog, takes one after 300 ms. So do the buttons that come up under the mouse after a click on one: a double click on "Restore" puts one entry back and not the next one too. `a_press_never_acts_on_what_nobody_has_seen` lets any change of the vault happen between two frames and then presses anything.

While an entry is edited the page shows none, so no key and no menu item finds one: what is in the form is not what is saved.

The lock screen fades for a moment over a vault that was just unlocked. The search, the letters and the arrows work at once, and no key uses an entry nobody can see yet.

Both questions take an answer only once they have been in view for 300 ms. The line that asks says with every frame whether all of it is inside the part of the page that shows (`StateLine::on_seen`). Asking scrolls the page back to it, and so does a Return while it is out of view, which answers nothing then.

### One press does one thing

A click arrives when the key or the mouse button comes up, and what counts is what was there when it went down. `ui::windows::press` notes that for quick access and for this window: when the press began, whether it was a key, and which menu was open. A key on a button of the page is a Return like the one in the list, so it waits as long after a question and counts from when it went down. VoiceOver's press is a click. The arrows go on while they are held. No other key does anything more until it comes up, and a Return that opened a form does not save it as well.

### What is drawn when

The four panes stand side by side and are cached, so a tick of the copy thread, of a one-time code or of the caret draws the pane it is in and no other. A countdown builds no row and no place, with 5,000 entries either, and a frame builds only the rows on the screen. The page of an entry with a one-time code is drawn as often as the ring of the code moves, ten times a second. The ring goes by the clock and makes no code, and it stands still under a dialog and for a seed nobody can read. Any other page is drawn once a second while a copy counts down. A pane that comes from the cache writes no node for VoiceOver, so while assistive technology is active nothing is cached.

The pointer over the list draws the rows on the screen again, since a row shows that it is under the pointer. The model builds nothing for it.

The line that says what was copied elsewhere makes the head of the list higher. A list that is scrolled keeps its rows where they are, and a selected row on the screen stays clear of the edge. At the top the rows move down.

When the arrows scroll the list down it stops where a whole row, or the head of a group, stands at its upper edge. The rest of a row under the head that sticks looks like a mistake. After the head has grown over a scrolled list that rest can show until the next key, since the rows keep their place.

A search that found nothing is said on the page, so the head of the list is empty then.

### The first star

The first time somebody makes a favorite, a starfish wobbles in the place of the star. `first_star_given` in the settings file says that it has been there. A vault that already has favorites sets it without the starfish, because its next star is not somebody's first. With Reduce Motion there is only the star.

### Keys

The view adds a key context, `MainWindow`, beside the one of the app while a vault shows and nothing lies over it. Return and Escape are bound to the unlock screen for the whole app. Inside the new context they mean the entry and the way back. A button that has the focus keeps Return for itself: Return on "Cancel" does not sign in.

Tab stays in a dialog that lies over the window, whatever has the focus when it opens. `tab_stays_in_the_dialog` tries every dialog in both directions.

| Key | Does |
|---|---|
| ↑ ↓ Home End | Move in the list, also from the search field |
| any letter, ⌘F | Search |
| ⏎ | The main button |
| Esc | Takes back one thing, the one opened last first: the wait for a code, a menu, a question, then the search |
| ⌘C, ⇧⌘C, ⌥⌘C | Copy the user, the password, the one-time code. A card and a network have their own in these places, see [entry-editor.md](entry-editor.md) |
| ⌘Y | Show the password for 6 seconds |
| ⌘N, ⌘E, ⌘D | New entry, edit, star |
| ⌘⌫, ⌘Z | To the trash, and back |
| ⌘R, ⌘L, ⌃⌘S | Sync, lock, sidebar |

⌘⌫ again takes the entry that is shown next, and ⌘Z brings them back one after another, the last one first. A press on an entry counts only when that entry was there as it began. When a sync took another one away and put it there, a press counts after 300 ms.

A vault can have its trash switched off. FerrisPass leaves that setting alone: ⌘⌫ asks on the page whether to delete the entry for good and says why, and the answer is a button, as in the trash. In the old window deleting still switches the trash on again.

⌘⌫ in the search field deletes what was typed and never an entry, as in every text field of macOS. "To the trash" in the menu works from there as well. ⌘Z after that takes the entry back, unless something was typed since: then it is the undo of the field. Held down it does one of the two and not the other after it.

The keys that copy, show, change or type an entry do nothing to one in the trash, and the head of the list says that it has to be restored first. The buttons on its page work. A copy made there does not put the entry among the ones that were used.

⌘D is the star here. In the old window it duplicates, which has moved to the menu of the entry.

## Secrets

- A value is read from the vault for the frame it is drawn in or the copy that is made of it. The view, the model, ids, names and sentences hold none.
- A password that shows hides after 60 seconds, or 6 with ⌘Y, on another entry, when a dialog opens, when another app comes to the front, and with the lock.
- Every copy goes through `ClipboardService::write_secret` with the time from the settings.
- A lock, or a change to another vault, takes along what was typed into the search, the messages, the menus and where the lists were scrolled to. `forget` names every field of the view, so a new one does not compile until somebody says whether it is about the vault. The place comes back with its vault as long as the app runs, a folder by its id. A tag does not, since its name is what somebody wrote.
- A field nobody has marked as protected is hidden like a password when it is called one or looks like one: "API Key (Prod)", "Netzwerkschlüssel", a token of GitHub or Slack, a long number in hex. Hosts, numbers of customers and words stay readable. `a_key_is_hidden_and_a_host_a_number_and_a_word_are_not` has both lists.

## What it does not do yet

These still have their old shape. The dialog for a folder and the vault switcher lie over the new window. Settings, a sync conflict and connecting a team vault take its place, below a strip as high as a title bar that moves the window. Above the settings the strip has the color of the ground.

A window that was saved smaller than 900 x 600, which the old one allows, opens at that size and in its place.

A failed save says what is wrong on the page of an entry. While no entry is shown, the foot of the sidebar has "Not saved" without a reason, and with the sidebar hidden nothing says it.

Not there, and therefore not drawn. The old window has these:

- renaming and deleting folders, bringing back a deleted one, and making one anywhere but in the list of places of the editor
- adding a vault that was not open before, from a file or from SharePoint; the vault switcher has only those that are known
- the button for an update; the settings have it
- a menu with the right mouse button, on an entry and on a folder
- the tags of an entry and how strong its password is, while it is not edited; the list of entries with a one-time code
- dragging an entry to a folder; "Move" in the menu opens the list of places

And these neither window has:

- typing user and password into another program from a button, "Type in" and "Type there"; ⇧⌘T and the menu bar do it
- the security page and its row in the sidebar
- the list of earlier versions; the page says how many there are
- what a sync brought: "New" and "Changed" at a row, "3 new" in the head
- a search through all unlocked vaults at once
- which vault belongs to a team: every vault has the ring of one's own
- making a new vault, importing, and joining a team vault

Before it can replace the old window it also needs the old screens translated, since German is off until then.
