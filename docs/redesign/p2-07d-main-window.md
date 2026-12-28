# P2.07 d: The new main window

The new main window: the sidebar, the list and the page of an entry, put together from the [parts](p2-07a-window-parts.md) and the [model](p2-07b-window-model.md), with every key and menu item of its first step. At first a debug build opened it when it was asked to. Now every start does, in every build.

Started from `rebuild` at `d2be2e9` on 2026-12-23.

## What it opens with

Place and size are those of the last time. A window that was saved smaller than 900 x 600, which 0.9.6 allowed, grows to that and keeps its place. One that nobody could reach on the displays there are now opens in the middle. Which folders are open is in the vault.

## How it is put together

```text
AppShell                 the root of the window: the lock screen, the two sheets over a vault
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
| `security.rs` | The pages ["Security" and "When someone leaves"](security-page.md), and the notice of an entry on them |
| `copy.rs`, `sign_in.rs` | Copying and showing a value; the main button and what changes an entry |
| `menu.rs` | The menus: what the list can be narrowed to, what else can be done with an entry, and what can be done with the row under the pointer |
| `folders.rs`, `drag.rs` | Making, renaming and deleting folders; taking an entry to one with the mouse |
| `edit/` | The editor, in the place of the page, see [entry-editor.md](entry-editor.md) |
| `on_screen.rs` | What a press can mean: what the last frame showed, and for how long |
| `title.rs` | The title bar that is not drawn, the smallest size |

`src/ui/legacy/shell/new_window.rs` puts the view into the window. `MainView` never asks the shell for anything. What it needs of it, the lock, another vault and the dialog that chooses files, comes in as functions when it is made.

### One selection

The model has the only selection there is. The state of the app holds the vault and knows of no entry that is shown, so every command says which one it means:

- What the view does itself (copy, show, edit, move, star, delete, take back, duplicate, sign in) takes the entry by its key.
- Typing into another window is the shell's, since it goes on when this window is behind. It asks the view for the entry (`entry_to_type`), which names none in the trash.
- A request from outside, "Show in FerrisPass" or an entry that was just made, waits in the state until the window can show it (`take_show_request`). It goes with its vault: after a lock, or when another vault comes to the front, nothing is left of it. An entry that is gone by then is not looked for.

`src/ui/legacy/shell/commands.rs` puts every command on the root and says for each whether it is about an entry. Under a dialog or the lock screen those that are end there with a word about it. `no_command_acts_on_an_entry_under_a_dialog` runs whatever command the root has, so a new one has to follow the rule or give a reason in the test. `every_command_means_the_entry_that_is_shown` runs each command with the focus in five places.

### A question is about the entry that is shown

"Delete for good?", the question before a production system, an open menu and a copy that waits for the next one-time code are all about one entry. `bring_up_to_date` compares the entry that is shown with the one it saw the last time and drops all four when it is another, whatever brought it there. The two questions also end with another place, kind or search, although that list may show the same entry. An answer names its entry too: a click that was made on one page and arrives on the next does nothing.

"Delete for good?" is also about what is in a folder, what it is called and where it is. When a sync changes one of these it is asked anew, and it goes when the folder is back from the trash or the vault has a trash again. A press in a menu answers neither question, not even on the row that would have asked it.

### A press means what was on the screen

Every key, menu item and button about an entry has one of four ways in, in `on_screen.rs`: by the entry, by the two large buttons, by the one button of "Security", or by "Take back". A folder on the page counts as an entry. The sidebar and the menus have ways of their own: the keys that change a folder go by the folder the keyboard is on, an entry that is dropped goes by the rows of the sidebar, and a row of a menu by the rows it had and their words. A menu that has other commands than when it was opened goes, and a press on a row runs what the row said, never what has come to its place. In the sidebar no key deletes, edits, stars, duplicates or moves the entry on the page, whatever stands under the keyboard there. The keys that only read it, such as ⇧⌘C and ⌘Y, work from there. The page and the head of the list note with each frame what they showed: which entry of which vault, whether it was in the trash, what the buttons said and did, and whether a question was open. The way in brings the model up to date once and compares. When it is not the same any more, the press does nothing.

What somebody chose by hand takes a press at once. What came there by itself, by a sync or under a dialog, takes one after 300 ms. So do the buttons that come up under the mouse after a click on one: a double click on "Restore" puts one entry back and not the next one too. When a sync closes a menu, the keys that stood in it do nothing for 300 ms either, not to the entry and not to the folder the keyboard is on by then. `a_press_never_acts_on_what_nobody_has_seen` lets any change of the vault happen between two frames and then presses anything.

While an entry is edited the page shows none, so no key and no menu item finds one: what is in the form is not what is saved.

The lock screen fades for a moment over a vault that was just unlocked. The search, the letters and the arrows work at once, and no key uses an entry nobody can see yet.

Both questions take an answer only once they have been in view for 300 ms. The line that asks says with every frame whether all of it is inside the part of the page that shows (`StateLine::on_seen`). Asking scrolls the page back to it, and so does a Return while it is out of view, which answers nothing then.

### One press does one thing

A click arrives when the key or the mouse button comes up, and what counts is what was there when it went down. `ui::windows::press` notes that for quick access and for this window: when the press began, whether it was a key, and which menu was open. A key on a button of the page is a Return like the one in the list, so it waits as long after a question and counts from when it went down. On "Security", where Return signs in to nothing, it is a press on that button. VoiceOver's press is a click. The arrows go on while they are held. No other key does anything more until it comes up, and a Return that opened a form does not save it as well.

### What is drawn when

The four panes stand side by side and are cached, so a tick of the copy thread, of a one-time code or of the caret draws the pane it is in and no other. A countdown builds no row and no place, with 5,000 entries either, and a frame builds only the rows on the screen. The page of an entry with a one-time code is drawn as often as the ring of the code moves, ten times a second. The ring goes by the clock and makes no code, and it stands still under a dialog and for a seed nobody can read. Any other page is drawn once a second while a copy counts down. A pane that comes from the cache writes no node for VoiceOver, so while assistive technology is active nothing is cached.

The pointer over the list draws the rows on the screen again, since a row shows that it is under the pointer. The model builds nothing for it.

The line that says what was copied elsewhere makes the head of the list higher, and so does a sentence about what cannot be done, by as many lines as it takes. A list that is scrolled keeps its rows where they are, and a selected row on the screen stays clear of the edge. At the top the rows move down.

When the arrows scroll the list down it stops where a whole row, or the head of a group, stands at its upper edge. The rest of a row under the head that sticks looks like a mistake. After the head has grown over a scrolled list that rest can show until the next key, since the rows keep their place.

A search that found nothing is said on the page, so the head of the list is empty then.

### Where a match is

During a search the sidebar marks the place of the selected match, by the rules of [the model](p2-07b-window-model.md#the-place-of-a-match). The mark is quieter than the one of a shown place: the surface a row has under the pointer, and the name in bold. The raised surface says that the list shows this place, and during a search it shows matches of the whole vault. The mark also moves with ↓, and the brightest surface of the window should not jump about beside the list. VoiceOver reads "contains the selected match" after the name and does not call the row selected.

The marked row comes into view once somebody has stopped typing for 400 ms, no further than it takes, and the keyboard stays where it is. From one match to the next in the same place nothing scrolls. Somebody who scrolls the folders in that moment is left where they are until the next match in another place, and while the keys are among the folders no match scrolls them. When the search ends in the place where it began, the sidebar is scrolled as it was before, unless the keys are still among the folders. While "What's new" is there instead of the list, no row is marked and none comes into view.

A press on the marked row ends the search and shows that place with the match selected, also when it was only the first match and when the search began there. The row stays where it was pressed. Tab comes to the marked row first, and without a match to the place from before the search.

### The first star

The first time somebody makes a favorite, a starfish wobbles in the place of the star. `first_star_given` in the settings file says that it has been there. A vault that already has favorites sets it without the starfish, because its next star is not somebody's first. With Reduce Motion there is only the star.

### Folders

The plus beside "Folders" and ⇧⌘N make a folder at the top of the vault. One inside another comes from the menu of that folder, or from ⇧⌘N while the keyboard is on its row. A new folder is a row with a field in it, where the folder will stand, and renaming turns the name in the row into the same field. There is no dialog. Return and a click elsewhere keep the name, Escape and an empty field leave everything as it was, and nothing is written before there is a name. While a dialog lies over the window or another app is in front, the field waits.

The head over the folders says "Folders". A folder at the top that holds only other folders, such as "Customers", takes its place with its own name. It is a head without a row then, so its commands are in the menu of the head.

Deleting a folder moves it to the trash with everything in it, and ⌘Z or "Undo" brings it back to where it was. In the trash it is one row, not a list of its entries, with a page that says what is in it and offers to restore it or to delete it for good. What is restored leaves the list, so the head of the list says where it is now: "Back in Private: Bank". A long name is cut to 36 characters there, and VoiceOver reads out all of it. Where the trash is switched off, the page asks first and says how many entries would go.

`VaultDocument::create_group` and `AppState::add_folder` are the one way to make a folder. They refuse a parent in the trash, for the command line too.

### The menu with the right mouse button

On an entry, also one in the trash, on a folder and on a vault. It has the commands that the "…" of the page and the keyboard have, in the same words and with the same keys, because all of them come from the table in `src/app/registry`. `Surface` says where a command is offered. On a Mac without a mouse button ⌃⏎ opens it for the row the keyboard is on. VoiceOver has an action of its own to show such a menu, and GPUI does not pass it on. With VoiceOver it is ⌃⏎ as well, or the "…" of the page.

A right click on an entry selects it, so the page shows what the menu is about. A folder or a vault is not opened by it; its row stays marked while the menu is open. The menu of a vault leads to its page in the settings, whether it is open or locked. "Show password" is left out, because the eye on the page does it where the value stands.

### Taking an entry to a folder

An entry can be dragged to a folder, to the open vault, which means no folder, and to the trash. Production systems as well, since nothing is signed in to. A place takes the color of a target only if the entry can go there, so its own folder stays as it is. A folded folder unfolds after a moment under the pointer and folds again, and the sidebar scrolls near its edges. The head of the list says where the entry is now, "Now in Work: Mailbox" or "Now in no folder: Wiki", and ⌘Z takes the move back. The list marks one entry, so one is dragged. When the entry on the page leaves the list by that, the page goes on with the next one, as after the trash. An entry that a sync moves stays on the page: somebody is reading it.

GPUI begins to drag after two points. A press that slips by up to six is still a click.

### Another vault

The first row of the sidebar is the vault that is shown. It stands above what scrolls, so its name is in sight however many folders there are. With other vaults the row opens the switcher and has a chevron at its end; without any there is nothing to choose and the row says the name. The other vaults stand below the folders, each with its marks for what is locked, unsaved or needs somebody. No vault is in the sidebar twice.

A vault that others get to has two rings instead of one, and VoiceOver hears "shared". The sign and the sentence in the editor go by `others_get_to_it`: a vault in OneDrive has neither until Microsoft has said that somebody else has it. What FerrisPass writes into a vault goes by the careful `is_shared` as before.

The plus beside the other vaults, or the row "Add vault" while there are none, offers the three ways there are: a new vault, a file on this Mac and a shared vault, under the name the first start has for it. The first and the last open a window of their own in front of this one, see [start-pages.md](start-pages.md). The file asks for its password here.

In the switcher the name of the shown one stands out and has a check at its end. In the sidebar its row has no surface: that is for the place in the vault. A sign that something needs somebody stands before the chevron.

⌘O opens the vault switcher over the window or the lock screen: a field to search in, the vaults of the sidebar with the same names, and the same three ways. The mark begins on another vault, an unlocked one first, so ⌘O and Return go there and the same keys come back. `src/ui/vm/switcher.rs` decides all of it.

While a lock waits for a save, neither leads anywhere, because no other vault can be opened then.

FerrisPass takes the shortcut of Quick Access with the last page of the first start or with the main window, whichever comes first. Before that there is nothing to show, and it should not hold a key of the whole Mac for nothing.

There is no page for no vault. When the vault on the screen is removed, the window asks for the next one of the list. With the last one gone the first start takes its place: that window opens before this one closes, and leaves the keyboard where it was. Escape on the lock screen goes back to a vault that is still open, and offers the others if there is none. `there_is_always_a_vault_or_the_first_start` does all of that in any order.

A file that is no vault changes nothing, whether it was chosen, dropped or opened from the Finder. The head of the list says so, or the line below the password field.

A file in iCloud Drive needs a copy on this Mac first. The window for one more vault waits for it and asks for the password, and this one stays as it is until then.

While a file is held over the window an area covers the sheet, or the lock screen, and says what letting go does. A file that cannot be a vault gets the reason there and no copper. There is no area under a dialog and beside the form of an entry, where letting go asks something first.

### A lock that waits for a save

A lock with a change that is not saved keeps the vault in memory and shows nothing of it but its name and what is missing. When several vaults wait it names all of them, says whose save failed, and the question whether to give the changes up is about all of them. Return presses the one button. One that was held down as the lock came presses nothing.

### What the list can be narrowed to

The menu in the head of the list has the kinds, then the entries with a one-time code, then the tags. Each choice is there only if it tells the entries of the place apart, so somebody without tags and codes sees nothing new. The one that is chosen stays there and in the head while anything has it, so it can always be taken back. Outside a search it is over once nothing has it any more. The tag that makes the star is not among them.

### Where the window says something

Three kinds of sentences have three places, and nothing comes up in the corner of the window.

- The answer to something somebody has just done stands where it was done: in the head of the list, or below the password field. `AppShell::answer` finds the place. A vault without an entry has no list. The slip of the notices answers there, before every notice that waits, for as long as the head of the list would. The answer belongs to the window and not to the state, so it goes with a lock, another vault and the first entry: it can name something out of the vault, and no lock screen may do that.
- What comes by itself or later is a notice: a copy that could not be deleted, a vault that is still in the list, what a lock took away. It lies on a slip of paper under the sheet, and at the foot of the lock screen, until somebody closes it or its reason is gone. The state keeps the notices (`src/app/state/notices.rs`), so a lock and a window that closes lose none. The oldest shows first and says how many more wait, "2 more". It is no page of several: there is nothing to go back and forth with, and each stays until it is closed. Two about the same matter are one. The slip never takes the keyboard, and Escape closes it only while the keyboard is on it. It comes under a hand that may be about to press something else, so its buttons and Escape mean it only if the press began after it had lain there for 300 ms, and a double click closes one.
- Why Auto-Type did nothing is such an answer while the window is in front. That it typed needs no word there, and the words about its countdown go when that ends. Over another app the small display says both, see [typing-display.md](typing-display.md).

`nothing_brings_up_a_toast` in `tests/architecture.rs` holds for all of the code that the corner stays empty.

### How strong a password is

The page of an entry says it in one line of its facts. The page, the form and "Security" ask the same judge, `Guess` in `src/keepass/document/health.rs`, and have the same three words. There is no line without a password, and none for a PIN, a card or a one-time code. `page_form_and_security_have_one_judge` compares them.

### A failed save is said once

One place says it in words: the page of the entry, or the line over the list while no entry is shown, or the foot of the sidebar while that line says something else. The page and the line lead to the sheet with the reason and the way out. The sign beside the vault stays, because it says which vault it is.

On ["Security"](security-page.md) the overview has a row for each vault that was not saved, and the row of the vault that is shown has the button. An entry whose new password did not get into the file says it on its page alone, without the notice of "Security" about the same thing.

Trying again changes nothing on the screen until it has worked, so the lines do not come and go with every attempt. Ferris stays away while a save has failed. The pages he would be on say the same without him.

### What the sync needs is at the foot

The foot of the sidebar says how the sync stands, and a press leads to where it goes on: another sync, the sign-in, the choice between two versions. Two states lead to the settings. The copy in the cloud can have a password this vault doesn't know, or take much longer to unlock than the vault does, and the question and its answers are there. And a sync that waits for the vault to be saved says so and needs nobody.

### A new version

One line above the foot of the sidebar, only while there is something to do: install a version, restart for it, or look at why one could not be installed. While it downloads it is a line to read. It takes its room from the places that scroll, so the foot stays where it is.

### Where the keyboard is

A list with the keyboard and no selected row has no frame around itself. If Tab or Escape led there, the first row has the ring, and an arrow key selects it.

### Keys

The view adds a key context, `MainWindow`, beside the one of the app while a vault shows and nothing lies over it. Return and Escape are bound to the unlock screen for the whole app. Inside the new context they mean the entry and the way back. A button that has the focus keeps Return for itself: Return on "Cancel" does not sign in.

The menu bar offers what these keys do at the moment, and the rest is gray. With no entry on the screen that is everything about an entry, from "Edit Entry" to the copies. While the keyboard is on a folder in the sidebar, "Edit Entry" and "Delete Entry" mean the folder. With a folder of the trash on the page they are the only two.

Tab stays in a dialog that lies over the window, whatever has the focus when it opens. `tab_stays_in_the_dialog` tries every dialog in both directions.

| Key | Does |
|---|---|
| ↑ ↓ Home End | Move in the list, also from the search field |
| any letter, ⌘F | Search |
| ⏎ | The main button. On "Security" that is the one of the notice, and never "Sign in" |
| Esc | Takes back one thing, the one opened last first: the wait for a code, a menu, a name, a question, the editor, then the search, or a step on "Security". A match that was picked stays selected, in its folder |
| ⌃⏎ | The menu of the row |
| ⌘C, ⇧⌘C, ⌥⌘C | Copy the user, the password, the one-time code. A card and a network have their own in these places, see [entry-editor.md](entry-editor.md) |
| ⌘Y | Show the password for 6 seconds |
| ⌘N, ⌘E, ⌘D | New entry, edit, star |
| ⇧⌘N | New folder |
| ⌘⌫, ⌘Z | To the trash, and back |
| ⌘O | Another vault |
| ⌘R, ⌘L, ⌃⌘S | Sync, lock, sidebar |

⌘⌫ again takes the entry that is shown next, and ⌘Z brings them back one after another, the last one first. A press on an entry counts only when that entry was there as it began. When a sync took another one away and put it there, a press counts after 300 ms.

A vault can have its trash switched off. FerrisPass leaves that setting alone: ⌘⌫ asks on the page whether to delete the entry for good and says why, as in the trash. The question stands where the buttons were and the answers below it, "Cancel" first and the one that deletes in red beside it. Whoever presses twice in the same place hits the question or "Cancel".

⌘⌫ in the search field deletes what was typed and never an entry, as in every text field of macOS. "To the trash" in the menu works from there as well. ⌘Z after that takes the entry back, unless something was typed since: then it is the undo of the field. Held down it does one of the two and not the other after it.

The keys that copy, show, change or type an entry do nothing to one in the trash, and the head of the list says that it has to be restored first. The buttons on its page work. A copy made there does not put the entry among the ones that were used.

While no entry is shown, the menu bar offers none of this, and the keys do nothing but let the head of the list say to select one first. ⌘⌫ says nothing, because after the last entry the head of the list offers the way back. The keys stay silent where the page is about something else: a form, an earlier version, a folder, a difference between two copies, the page about a version and "When someone leaves". In a vault without an entry there is none to select.

⌘D is the star here. Up to 0.9.6 it duplicated, which is in the menu of the entry now and opens the copy in [the editor](entry-editor.md).

## Secrets

- A value is read from the vault for the frame it is drawn in or the copy that is made of it. The view, the model, ids, names and sentences hold none.
- A password that shows hides after 60 seconds, or 6 with ⌘Y, on another entry, when a dialog opens, when another app comes to the front, and with the lock.
- Every copy goes through `ClipboardService::write_secret` with the time from the settings.
- A lock, or a change to another vault, takes along what was typed into the search, the messages, the menus and where the lists were scrolled to. `forget` names every field of the view, so a new one does not compile until somebody says whether it is about the vault. The place comes back with its vault as long as the app runs, a folder by its id. A tag does not, since its name is what somebody wrote.
- A field nobody has marked as protected is hidden like a password when it is called one or looks like one: "API Key (Prod)", "Netzwerkschlüssel", a token of GitHub or Slack, a long number in hex. Hosts, numbers of customers and words stay readable. `a_key_is_hidden_and_a_host_a_number_and_a_word_are_not` has both lists.

## To check on a Mac

1. Press ⌘E and ⇧⌘C with nothing selected, and hold one of them down. The head of the list says to select an entry first, there is no beep, and both are gray in the menu bar.

## What it does not do yet

- typing user and password into another program from a button, "Type in" and "Type there"; ⇧⌘T and the menu bar do it
- what a sync brought: "New" and "Changed" at a row, "3 new" in the head
- a search through all unlocked vaults at once
- which vault belongs to a team: every vault has the ring of one's own
- importing from another program
