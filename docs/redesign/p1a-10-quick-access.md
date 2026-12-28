# P1a.10: The quick access panel

Control-Option-Command-P opens a panel over whatever app is in front, without making FerrisPass the active app. It searches the open vault, says in the bar at its bottom what Return does, runs that action, copies through the clipboard service, and gives the keyboard back to the app behind it when it closes. While the vaults are locked, what you type waits under secure input for Touch ID. It opens over every state of the app, the hidden one included, shows the selected entry next to the list, and lists its commands in an action list. It has one size and keeps it.

The open and the locked panel came with [PR #31](https://github.com/elias-tilegant/ferrispass/pull/31), merged as `19d13f4`; the rest with [PR #44](https://github.com/elias-tilegant/ferrispass/pull/44):

| Commit | What |
|---|---|
| `478abda` | The panel over a hidden app, `src/platform/activation.rs` |
| `b964014` | One rule for a short SAP client, for the launch, the rows, the search and the footer |
| `ccc8a07` | The preview, a search without a match, the error line, a sign-in SAP GUI refuses |
| `d884e28` | The footer's menu |
| `4722b0c` | The main window back with the app after the panel closed over a hidden FerrisPass |

The layout described here is a later one: the search line, the rows, the preview with its cards, the bar and the action list, from the parts in [p1a-33a-quick-access-parts.md](p1a-33a-quick-access-parts.md). It took the place of the footer with its menu. What the panel does with a key, a copy and Touch ID stayed as it was, except where this page says so.

## Opening and closing

The shortcut, Control-Option-Command-P unless switched off in the Auto-Type settings, and Quick Access in the Window menu open the panel. One listener carries both global shortcuts, quick access and Auto-Type, on one `GlobalHotKeyManager` (`src/app/services/hotkeys.rs`). The panel is a `PopUp` window, which macOS makes a non-activating panel: it takes the keyboard while the app the user works in stays in front. It stands in the upper part of the main display and cannot be moved.

It closes on Escape, on Command-W, on the shortcut, on a click into another app, after an action that hands over to another app, when the vault is locked, and when another vault takes its place, unless the panel itself went on to that one ("No match"). Closing removes the window and activates nothing, so the app behind gets its window and its text field back. Escape takes one layer with each press: a wait for the next one-time code, then the action list, then the text in the search, then the panel. Once something was copied the text is no layer: one Escape closes the panel and the search stays, as with Command-W, because the copy is what the panel was opened for. Another row, the action list and the end of the copy don't change that. Typing or emptying the search does, and so does a copy that didn't happen or any press that came too early: the last try counts (`PanelVm::escape_empties_the_search`). Holding it takes no more than one. Command-W and Escape close the panel and nothing else, also while Tab has the keyboard on a card or a button, and Command-M does nothing while the panel is in front: the vault stays open and the main window stays as it was. The handlers that act on a window, Close Window, Minimize, Quit's window geometry and the lifecycle notices, act on the main window and never on the key window. The search and the id of the selected entry stay for two minutes after the panel closes, in the model (`src/ui/vm/panel.rs`); the entries it listed are dropped, the list is read again when the panel opens, and the selected row comes into view. The window is built anew each time. That a row was picked does not stay. When another vault takes the place of the open one, by locking or by switching, the panel closes and forgets the search too, so nothing of the first one is left in it.

## The window

The panel is 720 by 468 points, from the tokens `width.panel` and `height.panel`, open and locked, whatever it shows. With large text the window grows by the same factor as the text, so everything in it keeps its proportion, and it is never larger than the display without the menu bar and the Dock, which it stays clear of: nobody could move it out from behind them. Its origin is on whole points: AppKit widens a window that is not to the next whole point, and the panel would stand a point too high.

From top to bottom: 54 points for the search with the line under it, 370 for the results and the preview, 44 for the bar. The magnifier, the tiles and the text of the bar begin 16 points from the left edge; the cards, the action list and the button "Actions" end 16 points from the right one. The locked panel has the same line, the same bar and a page between them, so nothing moves when the vault opens.

macOS draws the corners, the hairline and the shadow. The window has no title bar, is opaque and filled to its edges, and nothing the panel draws on that ground has a radius of the window's. GPUI makes no borderless window of `titlebar: None`; it asks AppKit for a titled one whose content goes up to the edges, and AppKit rounds such a window. The comment on `window_options` in `src/ui/windows/panel/mod.rs` names the line in GPUI to look at with every update.

The hairline and the shadow follow the appearance of the window, not the colors the app draws. So wherever the theme is applied, `NSApplication` gets the light or the dark appearance chosen in the settings, or none for "System", which gives it back to macOS (`src/ui/ds/mod.rs`). This holds for every window of the app.

## Over every state of the app

A hidden FerrisPass, hidden from the Dock or with Command-W, stays hidden while the panel is open and after it closes. By default macOS unhides an app when one of its windows is shown, and the main window would come back behind the panel. A window whose `canHide` is off is exempt. So GPUI makes the panel off the screen with `show: false`, and `show_panel` in `src/platform/activation.rs` turns `canHide` off on it before GPUI shows it. FerrisPass orders no window in or out for this and never unhides itself.

A click in the Dock or Command-Tab brings FerrisPass back with its main window, as for any hidden app. So do Command-O, New entry, Roll a new password, Open FerrisPass and Settings in the panel, Return on an entry with nothing to open or copy, and Command-L when an unsaved entry or a running save holds the lock back, which activate the app. All AppKit calls in `activation.rs` run on the main thread through safe objc2-app-kit methods. The file forbids `unsafe`. If macOS has not made a new panel the key window after a second, the panel closes: it could not hear Escape or lose the keyboard, and hiding the app would not take it away. The wait pauses while the Touch ID dialog is up and starts again with its answer.

## Search and the rows

Typing ranks the open vault the way the main window's search does, at most nine rows, one for each of Command-1 to Command-9. An empty search lists favorites, then recently used entries, then the rest by title. A new query selects the first row; Up, Down, Command-1 to Command-9 and a click pick one. The arrow keys and the numbers scroll it into view. The rows are 48 points high however many there are, and the list scrolls. Down always moves on, also from a row nobody picked. The search field is labelled "Search in" and the vault's name. It has no box and no ring: the caret shows that it has the keyboard. Tab takes the keyboard to the cards and to the buttons of the bar, which show their ring then, and it stays there whatever the bar says meanwhile. It comes back to the search with a key that selects another row, after a click, when the mouse is let go beside what it was pressed on, and when the button that has it goes away, as "Clear now" does. The other keys of the panel work from a card or a button as they do from the search. Each row is named after its entry: the kind and the title, the role in words ("Production system"), the client, the user and the vault. The user of an SAP system is the one SAP GUI signs in with: `SAP_USER` as soon as anything is in it, and nobody where that field is protected or cannot be read. An SAP system whose role is known shows it as a word at the end of its row, next to the keys: Production in ochre, Quality, Development and Sandbox in the quiet color of the second line. A user name that is an address is shortened before its `@` when the line is too short, `petra.eng…@nordhafen-logistik.example.com`, and keeps its domain whole as long as that fits, on the row, on the card and in the bar. An entry with a website has the globe or the icon the vault holds for it, an entry with a text and nothing else the glyph of a note, and any other entry a key. A row that stands for the same system as others (the same SID and client) has the count in the bar. When their titles differ, as for two customers, the bar names the selected title as well: "Sign in to P01 100 Lindenau as N.WEISS". It compares only what the rows show. Rows that look the same, also where a character nobody sees makes the difference, say what tells them apart, on the row, in its name for VoiceOver and under the title of the preview: the name of the folder, the folders on the way to it where that name is the same too, or the host. Two folders whose names differ in spaces alone tell nothing apart. When nothing of that differs, only the count in the bar is left. The vault's name comes from its file. It is cleaned of control characters and direction marks, as are the title, the user, the folder and the host of an entry. A title nobody can read is "Untitled", and anything else nobody can read is left out. The panel shows an entry without its notes and its protected custom fields; of a note it says only that it is one.

An SAP client in `SAP_CLIENT` shorter than three digits reads as the launch writes it: 1 is 001, in the row, in the exact identifier "NHP 001", for the twins count and in the bar.

## What Return does

Return runs the selected entry's main action, which follows from what the entry has. An SAP system with a host, an instance and a password signs in through SAP GUI, and a web login with an http or https address opens its website. Any other entry copies its password, and one without a password is shown in FerrisPass. `registry::primary_command` decides this for Return, the bar and the action list. Signing in, opening a website and showing the entry close the panel; a copy keeps it open. Return always has an answer: it runs, the bar asks, or the bar says that it came too early ("Too early. Press ⏎ again."). Signing in and copying a password wait until the selected row has been fully in view for 300 ms and no vault is still being unlocked. Opening a website or showing the entry, which touch no secret, count for results that have been on screen that long, and one exact match in a vault that was open before the search opens at once unless it is a production system. Command-O closes the panel and shows the entry in the main window.

While Tab has the keyboard on a card or a button, Return and Space press that one, and the bar names no other action.

One press does one thing. macOS repeats a held key, and Return on a row of the action list closes the list, so the next repeat would mean the entry's main action; a question would answer itself. AppKit says of the event the app is handling whether it is a repeat (`src/platform/key_repeat.rs`), and a repeat of Return, Escape or a copy key does nothing. It is also the only one that knows of a key held down since before the panel was there. Besides, after Return or Escape the same key counts again only once it was let go. When the panel does not hear that, as while the Touch ID dialog has the keyboard, any other key or two seconds without a repeat do the same, and so does an answer in that dialog that leaves the vaults locked; the longest pause between two repeats that macOS offers is 1.8 seconds. A double click is one press too: when it began while the action list was open, on a row or beside it, its second half lands on the card that is there once the list is gone, and does nothing there. A click comes when the mouse button or the key is let go, and it counts from when that went down (`Began` in `src/ui/windows/panel/view.rs`), so a press from before the question is no answer to it. For a press by VoiceOver nothing goes down; it counts from when it comes, and the bar asks for a click, since Return may be somewhere else.

## The question before a production system

Mixing up a test and a production system is the mistake that costs most. So the bar asks before it signs in to one: "Production: press ⏎ again to sign in", in ochre, with the system, the client and the user behind it, "NHP 100 as N.WEISS". The system stays readable whatever else is in the bar; a long user name gets shorter before it does. Return again signs in. This is asked once for each system until its vault locks, with or without a search, whether or not the user picked the row, and a system confirmed in the main window is not asked about here. An earlier version had Return wait until a production system was picked. Whoever saw the marked row and pressed Return got nothing and had to find out that an arrow key was missing.

From an empty search the first row is selected without anyone having picked it. If it is a production system, a copy key asks too, "Production: to copy, press ⇧⌘C again", and so does Return whatever it does there. A click on a card or on a row of the action list asks for another click. The answer picks the row, so the next copy goes at once. After Down, Command-1 to Command-9, a click on the row or a search, only signing in asks.

The answer counts once the question has been drawn for 300 ms (`src/ui/vm/question.rs`), so a double press does not go through it. It has to be the same press, Return, the same keys or a click, for the same command on the same entry, and no repeat of a held key. Another selection, another command, opening or closing the action list, Tab, Escape, a new search, any change of the open vault and closing the panel take the question back. So does the keyboard going from a card back to the search, when Return asked about the card: there Return means the main action. The question may come before the row was in view for 300 ms, since it runs nothing; the answer may not. VoiceOver reads the question out at once.

Which commands ask is `registry::asks_first`, the one place for it. That a sign-in was confirmed is kept in `AppState`, never on the disk, for both windows, and goes when its vault locks (`src/app/confirmed.rs`). It is kept by what the sign-in goes to, which is the server, the instance, the system, the client and the user, as a digest without any of these values. So two entries for one system ask once, and an entry that leads to another system by now asks again.

## When SAP GUI does not start

When SAP GUI cannot be started for the entry, the panel stays open and says so in the bar. The entry then does not count as used.

## A password SAP GUI cannot be handed

SAP GUI gets a sign-in as a file of `name=value` pairs with `&` between them, and SAP documents no way to write a `&` or `=` that belongs to a value. A password with one of them, or with a line break, stays out of that file. SAP GUI starts all the same and shows its logon screen with the client, the user and the language filled in, which is what SAP documents these fields for.

FerrisPass copies the password for that screen, by the same path as every copy. It stays on the clipboard for as long as a launch file would be kept, or longer if the settings keep copies longer, because SAP GUI takes a while to start. The panel closes, and the small display over the app in front says that the password is copied and can be pasted ([typing-display.md](typing-display.md)). It does not say which character was in the way. In the main window the line under the button says the same.

The password is copied only after macOS was asked to open SAP GUI. When no app on the Mac opens such a file, the bar says that SAP GUI did not start and nothing is copied. The display goes with that copy, with the next one and with the next sign-in: ⌘V would paste something else then. Before a production system the question comes first, as always. A server, a user or another value with such a character still keeps SAP GUI from starting: without it the sign-in would go somewhere else. The command line refuses such a password as before, because nobody may be there to paste it.

## Copies

Command-C copies the user name, Shift-Command-C the password, Option-Command-C the one-time code and Shift-Command-L the address. With text selected in the search field, Command-C copies that text instead, as in any field; the other keys do not change. Which of them wait, and for what, is in [p1a-32-copy-shortcuts.md](p1a-32-copy-shortcuts.md). Every copy of a value, from a key, a card of the preview or the action list, goes through `ClipboardService::write_secret` with the clear time from the settings; the panel has no other way to the pasteboard than this and the field's own copy of selected text, and Cut in the search field writes nothing. A copy keeps the panel open, the entry's row and the card of the value change color for 120 ms, the bar says what was copied and in how many seconds it is cleared, a copper line on the line under the search shows the same time, and a copied password or user name counts as using the entry. "Clear now" in the bar, or a click on the copper line, clears the copy at once. The button is there while the clipboard holds a copy of FerrisPass's, also one that is kept; the line runs while that copy has a time. Both and the seconds come from one answer, `CopyClock::shown`, read once for a frame, so they never disagree: when something else was copied, they go together. Every action acts on the entry the panel selected, by its id, never on the main window's selection.

## The preview

The selected entry shows at the right of the list, from the first row on, on a surface slightly set off, 316 points wide: its title on up to two lines with the vault's name at the end of the first, a line that says what it is, such as "Production system · Client 100", and a card for each value it has, the user name, the password, the one-time code and the address, in this order. An entry that is neither an SAP system nor remote access is called a login only when it has the address of a website, and a note only when it has a text and nothing else; for a door code or the password of a Wi-Fi the line stays empty. An address shows its host first, without `https://`, and the rest of it is cut off before a letter of the host is. A password in front of the host does not show, also not behind more slashes than an address needs or behind a domain, as in `smb://CORP\nora:…@files.example`. A value the entry lacks leaves no gap. A note says that you read it in FerrisPass, and any other entry without a value that there is nothing to copy. Each card names its value and the keys the command table has for the copy, and a click anywhere on it copies. All four cards fit under a title of two lines; on a display so low that they do not, the cards scroll.

The password shows as dots and the one-time code as "••• •••" in its ring with the seconds it has left. Neither value reaches the preview: a password card takes none, and of the code only the time comes in (`CodeTime` in `src/ui/windows/panel/parts.rs`). There is no button to reveal either. So nothing in the panel depends on whether VoiceOver runs, and no app that reads the tree through accessibility access gets the password or the code. The ring is drawn again ten times a second while it shows, and not at all otherwise, also not for a code whose secret nobody can read. The password is read by the selected entry's id when it is copied or handed to SAP GUI, and kept nowhere.

## No match

A search without a match puts a page in the place of the list and the preview: "No match in" and the vault's name, that Escape clears the search, and the button "New entry" with Command-N, which closes the panel and starts a new entry in the main window. A vault without an entry says that nothing is saved in it yet, with the same button. Where the page has less room than it needs, on a low display with large text, it scrolls and its buttons go under each other. These buttons have a line around them, since the surface of a secondary button is next to that of the page in dark. While the action list is open they are gone and leave their room, since the list has the same commands and would lie over them.

### Another vault

The panel searches one vault, the one the main window shows. While others are unlocked, the empty search field names it, "Search in “Work”…", and the bar still says beside the results that the others aren't searched.

When nothing is found, the page has a row for each other unlocked vault, "Search in “Club”", between the sentence and the button. They stand by name, as vaults do in every list, and two vaults of one name say their folder. There are at most five; the sentence says how many vaults are left for the main window. The first one this search has not been in yet is selected, so Return on and on goes through all of them. Up and Down choose another row and stop at both ends, a click takes one, and the bar says what Return does. A row counts like a result: it has to be on the screen for 300 ms, a key that is held takes none, and the second half of a double click neither.

A row shows that vault with the same search. It is the switch of the vault menu (`switch_to_unlocked`), so the main window shows the vault too, and it is the vault Auto-Type looks in. The search of the main window stays its own. Only the words of the search go along; the results, a question and a wait for a one-time code were about the vault before (`go_on_in_the_vault_that_is_shown`).

The switch would throw away an entry in the main window that is not saved yet, and the vault menu asks about that. The panel does not, since the question would stand in a window behind another app. While there is such an entry the page has no rows. It says that the entry has to be saved first, and "Open FerrisPass" leads there. It is looked at again with the press (`search_on`).

The name of a folder that is being written in the main window waits there while the panel is in front. Going on in another vault keeps it first, as a click on that vault in the sidebar does, also under a dialog. If the vault does not take the name, because the folder would lie too deep, the panel stays with this vault and shows the main window, which says why. A question there, such as whether to delete something for good, goes unanswered with its vault, and so does the search of that window; both do in the vault menu too.

One search over all vaults at once is not there yet.

## The bar

One line at the bottom, and no second place where the panel says something. At the left stands what Return does, with its key. In its place stands what failed, in carmine, or the question before a production system, in ochre. Next to it is room for one short sentence without a button: what was copied and when it is cleared, that nothing was copied, that the next one-time code is waited for, or that the clipboard was cleared. When there is nothing of this kind to say, it holds what can be read later: that the menu bar item may be hidden, that two rows show the same system, or that other vaults are not searched. At the right stand "Clear now", while there is something to clear, and "Actions" with Command-K.

When the line gets tight, the action gives what it can do without: a title loses its middle behind the system and the client, and a user name that is an address its end, as in the main window, so that the person in front of the `@` stays. The system, the client and the user stay, and so does what can be read later, as long as that is enough; then that goes, and it goes as a whole. What just happened stays whole in any case, and the action leaves it the room: next to it, signing in goes by its short word, "Sign in", since the system and the user stand in the preview. The sentences for what failed are short enough to stand next to "Clear now" in both languages.

What failed is a website that did not open, a value that could not be copied or SAP GUI that did not start. VoiceOver reads it out at once, and it stays until the next key. Its text is a fixed sentence and names no entry, user or host. For a copy it says which value it was about and whether the entry has none or it could not be copied. A failure takes an earlier confirmation away, and a confirmation an earlier failure.

VoiceOver reads the rest of the bar with the element that has the keyboard, as its description. It does not read a description again when it changes, so what just happened is a text of its own that it reads out when it is done with what it says: "Password copied", without the seconds, which count down. The question is read out at once, with what it is about. Copying the same value twice, or the same question asked again, is read out twice. On a Mac AccessKit reads out only the value of a live node; the roles alert and status alone do nothing there.

## The action list

Command-K or a click on "Actions" opens the action list above the bar at the right, in the place of the preview's cards. The title stays over it, since the list is about that entry. It is as high as its rows and no higher than the room there. Ten rows, all that a website can have, show at once. A system with a website and a one-time code has eleven, and then the list shows nine and a half, so that the cut row says that it scrolls; the row the arrows stand on is always in view. It holds the commands the command table offers in the panel for the selected entry, each with its keys and its word from the table: the entry's main action, its copies, the address and Show in FerrisPass, then, under a line, Roll a new password, Open FerrisPass, Lock everything and Settings, in the order of the command table, which is that of the menu bar item's menu too. The row of the entry's main action shows Return. Open address is left out where Open website already stands, and so is closing the panel, which is on Escape and Command-W: next to an open list the word would not say which of the two it closes. With no entry selected, as on the page without a match, the list starts with New entry, so the first row is never the one that locks. Roll a new password, also on Option-Command-G, opens a new entry in the main window with a password from the generator in it; a form there that holds a draft stays as it is. The list offers what can work: an entry whose host or instance is in a protected field has no "Sign in", since signing in reads neither.

While the list is open the arrow keys and Return are its own, and the bar says what the selected row does, so Return never does something else than what stands there. A click runs a row too. On a row that asks first, the list stays open with the arrows on that row and the bar asks; the same press again runs it. A click means the entry the list was drawn for; when a sync has put another one in its place, it runs nothing. Every row asks what its key asks, `PanelVm::press`. A row that comes too early runs nothing and leaves the list open, so the next press means the same row. When a command fails, as when a sync took the value away a moment ago, the list closes, since the bar says why. The keys of the commands work with and without the list; a copy key acts on the entry and closes it.

Escape, a second Command-K, a press outside the list, typing and a pick in the results, by a click or by Command-1 to Command-9, close it. A press outside closes the list. On a result it picks that one too. It does nothing more: where a card stands without the list it copies nothing, since the card is not there, "Clear now" and the copper line clear nothing, and the press on "Actions" that closes the list does not open it again. When the results change under it, it stays only as long as its entry is still the selected one, with the arrows on the same command also when the rows are others now. The search field keeps the keyboard all the time. The result behind the list is drawn on the neutral surface and no longer says it is the active descendant, so exactly one element does, the selected action. The ring of the one-time code rests behind it. The button "Actions" says with its expanded state that the list is open; there is no announcement besides.

## Locked

While the main window has no open vault, the panel is the locked panel, also when another vault is still unlocked. With Touch ID set up, what you type goes into a buffer and shows as dots, in a field with the place and the size of the search in the open panel. Under it Ferris sleeps on his chest, a still picture, over the title, which is "FerrisPass is locked", or "The vault in the main window is locked" while another one is unlocked, over one sentence, which says that you can type already or that the search starts after unlocking, and over the one button with its key. The bar does not repeat the button. It is empty but for "Open FerrisPass" with Command-O at its right end, where the button is for Touch ID; where the button opens FerrisPass itself, or while a vault is being unlocked, it is empty. Secure input is on from the moment the locked panel is the key window, before the first key, and never while another app is still in front; it is off only while the Touch ID dialog has the keyboard. While the dialog is up, characters, Backspace and Escape that reach the panel are dropped: without a Touch ID sensor in reach the dialog asks for the Mac password, and macOS can leave the keyboard with the panel until you click the dialog. Touch ID starts only from Return or a click on "Unlock with Touch ID", never on its own. After the answer the panel makes itself key again before it takes the next Return. After unlocking, what was typed becomes the search, unless 30 seconds have passed since its first key or it is several words without a match, which looks like a password typed into the wrong window. The buffer is wiped after 30 seconds, on Escape, on a click elsewhere and when the panel closes, and never lands in the recently used entries. The locked panel shows nothing from a vault: no entry, no number of results and no vault's name, not that of a vault whose file is gone and not that of the one being unlocked. While an unlock is under way the title says so instead. The dialog of macOS names no vault either: "FerrisPass is trying to unlock your vault." It has no action list. Without a sensor in reach the button says "Unlock with Mac password". Where only the main window helps, before Touch ID is set up, when there is no vault yet or the vault's file is gone, there is no field, and the button that opens the main window is on Return too. Return waits there while the header of a vault with Touch ID is still being read, since Touch ID may follow, and until then the button does not look like the one Return presses. Before Touch ID is set up, the sentence under the title about the vault in the main window says "there" and does not name the window again. When the field goes away under typed text, the text and secure input go with it. While the panel still offers Touch ID, a failed unlock is said until the text changes, in carmine and read out by VoiceOver at once, as in the bar of the open panel; a cancelled one is not. Typed text that ran out after 30 seconds is named, also when a key finds that out before the clock does, and so is text that did not become the search after unlocking, or that went because macOS refused secure input when the keyboard came back. An unlock without typed text says nothing of a search. The field says to VoiceOver what the title says, and what is said about lost text is read out. The unlock screen's own automatic prompt waits while the panel's attempt runs.

## Deviations

- An empty search shows favorites, recently used entries and the rest as one list, without headers between them.
- The action list has no filter: typing closes it and goes into the search.
- The rule that drops several words without a match runs when the typed text is handed to the search, after Touch ID, since the locked panel searches nothing before.
- The preview sets no `sharingType`; whether that keeps a window out of screen recordings is still to be tried.
- The panel's window is found among the windows `NSApplication` lists, by its class `GPUIPanel`, not through GPUI's window handle, which needs `unsafe` to read. The panel is the only `PopUp` window of the app. Check both when adding another one or changing GPUI versions.
- The vault filter at the right of the search and the heading over the results are not there yet. They come with the search over several vaults.
- Going on in another vault, in a search without a match, unlocks nothing: a vault that is locked has no row.

## What the tests show

The panel's tests open the main window over a test vault the way the app does and then the panel as a second window, and drive it through its keys, actions and clicks (`src/ui/windows/panel/tests.rs`, `tests/apps.rs`, `tests/copying.rs`, `tests/action_list.rs`, `tests/presses.rs` and `tests/question.rs` next to it, `locked/tests.rs`). They read the accessibility node of each row, the cards of the preview, the bar, the action list and the search group, the place of each part in the window, and the copies a fake pasteboard got. They show the rankings, the question before a production system, Return's gate, every copy going through the clipboard service with its clear time and the main window's selection staying untouched, the window handlers acting on the main window only, the two minutes, the ids `fp.panel.row.0` to `fp.panel.row.8` with no title, user or host in them, the model's `Debug` output naming no entry, and the notes and protected fields staying out.

The test platform cannot hide an app. The tests hold what keeps a hidden app hidden: the panel is made off the screen and shown once per opening through `activation`, the native code turns `canHide` off before it shows the window, each way of closing leaves only the main window, and no code outside tests unhides the app, orders a window in or out or changes its opacity. For the preview, the secret "sp-pw-7Qx" and the current one-time code, as they are, in threes and in pairs, are in neither the title, the second line and the vault's name nor in any property of a card's node. In the source, the code is read in one statement that keeps only its time, and `password_for_entry` is not called while the panel draws. A click on the password card copies the panel's entry, not the main window's.

For the layout, the tests compare the places of the parts in the drawn window: the left and the right edge that everything shares, at both text sizes; the search, the list, the preview and the bar in the same place whatever the panel shows; the locked field, line, page and bar where the open ones are, also while the vault is being unlocked; every row 48 points high, for one result and for nine; all four cards in the preview under a title of two lines; the longest action list under a title of one line and of two, and on a display lower than the panel; the focus ring of every card, whole; and every sentence about what just happened or failed as wide in the bar as with all the room there could be, in both languages and at both text sizes.

For the action list, they compare its rows with the command table and run each of them, by Return and by a click. No row that touches a secret runs on a production system nobody picked without the question, or before the 300 ms, and the bar's sentence is read next to what then happened. Exactly one row claims to be the active descendant with the list open and closed. `tests/question.rs` asks and answers: once for each system until the vault locks, only 300 ms after the question was drawn, not from a held key, and not after anything else happened. `tests/presses.rs` holds Return and Escape down, clicks twice on a row, lets another entry take the place of the one a row was drawn for, and presses Return on a card and on the buttons of the bar.

For the locked panel, a fake of secure input and an in-memory Touch ID store show secure input from the first key moment and never while the panel is open but not key, its release while the dialog is key and its return after, the buffer wiped on every path and replaced while the panel stays key and locked, Touch ID only from Return and the button, and the typed text reaching the search only after the vault opened.

Source scans hold what a runtime test cannot reach: no `cx.activate`, and `show_main_window` only in `show_in_app`, which Command-O and the commands that need the main window use, no pasteboard call but `write_secret`, no log line, no live text but those of the bar and of a notice on the locked page, no handler reading the key window, no `unhideWithoutActivation`, `orderOut` or `orderFront` anywhere, `setCanHide` only in `activation.rs`, and no radius on what fills the window. `tests/architecture.rs` lists every call of `activity::touch`, `confirm` and `unlock_from_panel` with its function.

The characterization tests are unchanged and pass.

## What was checked on a Mac

The open and the locked panel were tried with a preview build before they were merged; the list is in PR #31. Without VoiceOver, Control-Option-Command-P opened the panel; with VoiceOver running it did not (Limits). The checks for the hidden app, the preview, a search without a match, the error line and the menu, and the 50 alternating presses of both shortcuts, are listed in PR #44 for a run by hand with the preview build.

## The security contract

The [contract](../../SECURITY.md#security-contract) was updated after the panel merged. The clipboard tests follow a copy from each part of the panel to the service. The privacy tests distinguish the words an assistive app reads on a row from the ID it uses to find that row.

| Rule | Tests |
|---|---|
| Keyboard and search field | `the_keys_in_the_action_list_work_in_the_panel`, `copies_go_through_the_clipboard_service_and_keep_the_panel_open`, `return_runs_the_main_action_of_the_kind`, `the_search_fields_own_copy_and_cut_go_by_the_panels_rules`, `arrow_keys_and_cmd_c_reach_the_panel_while_the_search_field_is_focused` |
| Preview | `preview_copies_go_through_the_service_and_keep_the_panel_open`, `the_preview_reads_the_entry_of_the_hit_not_the_main_selection` |
| One press, one action | `a_held_return_runs_one_row_and_nothing_after_it`, `a_held_return_copies_once`, `a_held_escape_takes_one_layer`, `a_double_click_on_a_row_copies_what_the_row_says`, `a_click_on_a_row_means_the_entry_it_was_drawn_for`, `the_click_that_closes_the_list_copies_nothing`, `return_presses_the_card_or_button_that_has_the_keyboard`, `return_waits_while_an_unlock_is_under_way` |
| A new entry in the same place starts the 300 ms again | `an_entry_that_takes_the_place_of_another_starts_the_time_again` |
| Production systems | `return_asks_before_it_signs_in_to_a_production_system`, `a_sign_in_is_asked_about_once_until_the_vault_locks`, `what_was_confirmed_goes_with_the_vault_it_is_in`, `every_main_action_on_an_unpicked_production_system_asks_first`, `nothing_secret_leaves_an_unpicked_production_system_unasked`, `the_answer_counts_300_ms_after_the_question_is_drawn`, `a_held_key_does_not_answer_its_own_question`, `a_return_held_from_before_the_panel_asks_nothing`, `whatever_else_happens_takes_the_question_back`, `an_entry_that_becomes_production_is_asked_about` |
| Nothing of a vault that is gone | `a_closed_panel_keeps_the_search_and_no_entry`, `another_vault_in_its_place_closes_the_panel` |
| Action list | `no_row_gets_past_the_question`, `a_row_on_an_unpicked_production_system_asks_first`, `the_list_waits_the_same_300_ms`, `the_bar_says_what_the_selected_row_does_and_return_does_it`, `a_click_runs_its_row`, `the_rows_are_the_command_table`, `panel_more_lists_every_panel_command` |
| "Clear now" only for a copy that is still there | `clear_now_and_the_thread_go_together`, `the_thread_and_clear_now_go_with_the_same_frame` |
| Single clipboard path and timer | `the_panel_never_touches_the_pasteboard`, `the_secret_field_never_touches_the_clipboard`, `a_copy_is_cleared_after_the_time_the_settings_give` |
| Logs and result row IDs | `nothing_in_the_panel_logs_a_title`, `the_locked_panel_never_logs`, `the_panel_model_debug_names_no_entry`, `panel_ids_carry_no_title_user_or_host`, `a_row_is_named_after_the_pattern_and_never_by_the_letters_prd`, `an_accessibility_id_takes_literal_names_only` |
| Website and SAP errors | `a_failed_website_is_said_in_the_bar_without_the_title`, `a_refused_sign_in_is_said_in_the_bar_and_keeps_the_panel_open` |
| No name while locked | `the_locked_panel_names_no_vault`, `the_panel_prompt_names_no_vault`, `the_locked_panel_shows_nothing_from_a_vault`, `every_locked_case_renders_its_sentence` |
| Preview and locked input | `the_preview_shows_the_user_and_hides_the_secret_and_the_code`, `only_build_names_what_the_locked_panel_draws`, `typed_keys_show_as_dots_and_never_as_a_value`, `only_the_dots_show_how_much_was_typed` |

The log scans cover the panel and view model sources. They can miss direct writes to stderr and calls in helpers outside those folders. The website error test uses an entry without a user name. The preview scan reads the statement that takes the code and cannot follow a helper it might call.

## Limits

- The test platform knows no window kinds, never activates an app, cannot hide one and makes a window key only when a test asks it to. That the panel is a non-activating panel over another app, that the app behind keeps the front and gets the keyboard back, that macOS takes both shortcuts on one manager, and that the main window stays off the screen over a hidden app need a run on a Mac.
- Earlier versions unhid the app, ordered the main window out and hid the app again after the panel closed. On a Mac the window came back behind the panel or flashed when the panel closed, and each fix left another order of events open. That code is gone.
- An isolated run on macOS 27.2 with empty GPUI windows and `show_panel` itself passed all 18 checks: over the hidden app the panel was visible and key while the app stayed hidden and the main window off the screen, three times in a row and when closed and reopened at once; the main window came back on request; and a visible or minimized main window was left alone. Hiding the app while the panel was open left the panel on the screen but took the keyboard from it, which closes it in the app; the run with empty windows could not show that. It did not cover the menu bar item, full-screen Spaces, Stage Manager or VoiceOver.
- With the app on macOS 27.2, over a hidden FerrisPass: the panel opened and closed without the main window, also over a full-screen app, and the Dock, Command-Tab, the panel's commands and Settings in the menu bar menu brought it back.
- After Settings in the menu bar menu, macOS went on listing FerrisPass as hidden while its main window was in front. The cause was the menu bar item, not the panel: see `p1a-11-menu-bar-item.md`.
- Without a Touch ID sensor in reach, the dialog for the Mac password opened from the panel does not have the keyboard until you click it. FerrisPass is not the active app then.
- Repeat on a Mac with the app: the main window stays out of sight while the panel opens and closes, and a Dock click, Command-Tab and Command-O each bring it back. Try it over a full-screen app too.
- `activation.rs` uses objc2-app-kit's `NSApplication` and `NSWindow`, whose features GPUI and the GPUI Kit turn on for their own use of the crate; `Cargo.toml` lists only the features FerrisPass used before.
- VoiceOver is not part of this step. The tests keep secrets and codes out of the accessibility tree, which apps with accessibility access read too, but no one has listened to the panel with VoiceOver yet. With VoiceOver running, Control-Option-Command-P and Control-Option-Command-V very likely never reach FerrisPass, since Control-Option is the VoiceOver modifier; whoever needs both can set the VoiceOver modifier to Caps Lock in the VoiceOver settings.
- `global-hotkey` keeps its event sender private, so the tests put events on a per-thread stand-in; the drain of the real channel is not exercised by a test.
- The panel opens on the main display, not on the display with the pointer.
- Vaults carry no kind yet, so the rows and the preview show no badge; rows name no customer other than in the title.
- While the panel is open, the Auto-Type shortcut does nothing, and nothing says why.
- The bar names the title of one of two like systems only when it can name the user, that is when signing in uses the client and the user the row shows. Otherwise it says "Sign in" and the count.
- A website fails in the panel only when its address is refused: GPUI's `open_url` reports nothing back. Every launch error but a refused password gives the same sentence.
- The action list's row for a main action with keys of its own, such as Copy password, shows Return and not those keys.
- macOS draws the corners, the hairline and the shadow, so no test sees them. How the edge looks over a light and a dark desktop, with the app's appearance other than the system's, is to be looked at on a screen.
- The dialog of macOS for Touch ID speaks the language of the Mac, and the reason FerrisPass gives it stands in it in the language of FerrisPass. The dialog of the main window's unlock screen names the vault's file: it unlocks one vault of several, and the panel's sentence would not say which.
- A user name whose part in front of the `@` alone is too long for its line loses the end of that part too.
- The date of the last change does not help to tell two like rows apart: it is kept as an English phrase for the main window. Two entries with the same title, user, folders and host look the same in the panel.
- Whether an event is a repeat comes from AppKit and is a stand-in in the tests; that it holds for each of the panel's keys needs a run on a Mac. A key repeat slower than two seconds, which macOS does not offer, would count as a new press for the panel's own count.
- The panel asks about a system by its entry. Two entries for the same system are asked about one by one.
- Any change of the open vault takes an open question back, not only one of its entry.
- On a display lower than the panel the window is cut to the display; the bar stays, and the results, the cards and the action list scroll.
- Copying or opening the address and showing the entry in the app touch no secret, so neither the question nor the time in view holds them back when they are chosen by their own key or row. When they are what Return does, Return asks on a production system nobody picked.
- The one-time code comes from the state as a plain `String`, which is not overwritten when dropped, also when the preview only wants its time; a copy moves it into a `Zeroizing` string at once.
- The test platform never shows a Touch ID dialog and never moves the keyboard on its own; the tests let another window take key status in the dialog's place. That macOS gives the panel key status back after the dialog and that `ioreg` shows the secure input PID while the locked panel is key need a run on a Mac.
- The panel keeps its own copies of the search's rule for an exact match and of the launcher's rule for the user it signs in as; `names_exactly_as_the_search_does` compares the first over a set of entries, nothing compares the second.
- The locked panel's field takes printable characters and Backspace, nothing else. When macOS refuses secure input, the panel says it needs the main window until it is opened again.
- Opening the panel on the welcome screen puts the most recent vault on the unlock screen, which stays there when the panel closes without unlocking; no test holds that.
- The source scans read text: a call made through a macro, a function in another file or a name brought in under another name gets past them.

## Mutation probes

Each rule was checked by taking it out on a clean tree and running the tests named; the changed lines and the red output are in PR #31 for the open and locked panel and in PR #44 for the rest. The table shows the state of those two, with the names the tests have now. The probes of parts that are gone, the secret field in the preview, its copy buttons and the footer's menu, are only in PR #44. The copy keys have moved since, and the probes for them are in [p1a-32-copy-shortcuts.md](p1a-32-copy-shortcuts.md). Every probe turned its tests red, except where the table says otherwise.

| # | Test | What the probe changes |
|---|---|---|
| 1 | `drain_pressed_hands_both_shortcuts_on` | `drain_pressed` hands on only the first press (`.take(1)`) |
| 2 | `cmd_w_and_escape_close_only_the_panel`, `no_handler_reads_the_active_window` | `close_main_window` takes `cx.active_window()` instead of the main window |
| 3 | `cmd_w_and_escape_close_only_the_panel` | `ClosePanel` calls `request_window_close` instead of closing the panel |
| 4 | `copies_go_through_the_clipboard_service_and_keep_the_panel_open`, `the_panel_never_touches_the_pasteboard` | the copy writes with `cx.write_to_clipboard` instead of `write_secret` |
| 5 | `a_row_is_named_after_the_pattern_and_never_by_the_letters_prd` | the role word taken from the letters of the role |
| 6 | gone with its rule: from an empty search Return waited until a production system was picked | |
| 7 | `the_quick_access_hotkey_counts_as_activity`, `activity_is_touched_only_where_listed` | `activity::touch(Hotkey)` removed from the loop |
| 7 | `keys_and_clicks_in_the_panel_count_as_activity` | `activity::touch(Panel)` removed from the panel's key interceptor |
| 8 | `an_accessibility_id_takes_literal_names_only`, `panel_ids_carry_no_title_user_or_host` | the row's id built from the row's name, leaked to a `&'static str` |
| 8 | `raw_accessibility_ids_are_applied_in_one_file` | GPUI's `accessibility_id` with a text, on the locked panel's sentence |
| 9 | `search_and_selection_are_forgotten_after_two_minutes` | `MEMORY` ten minutes |
| 10 | `the_panel_never_activates_the_app` | `cx.activate(true)` when the panel opens |
| 11 | `only_http_and_https_open` | `web_url` lets any other address through |
| 12 | `one_manager_carries_both_registrations` | `HotkeyRegistry::register` makes a new manager for each shortcut |
| 13 | `arrow_keys_and_cmd_c_reach_the_panel_while_the_search_field_is_focused` | Up, Down, Cmd+C and Cmd+1 to Cmd+9 bound in `Panel` instead of `Panel > Input` (stays green: a single-line Kit field has no handler for Up and Down, and its own Copy is caught at the panel's root) |
| 13b | same | 13, and the root no longer catches the field's Copy |
| 14 | `panel_actions_use_the_panel_selection_not_the_main_windows` | Cmd+C copies through `copy_selected_value(Password)`, the main window's selection |
| 15 | `an_empty_search_lists_favourites_then_recent_then_the_rest` | the empty search ranked through `rank` |
| 15 | same | a favorite used recently listed among the recent as well |
| 16 | `quit_and_notifications_from_the_panel_go_to_the_main_window`, `no_handler_reads_the_active_window` | Quit stores the geometry of `cx.active_window()` |
| 17 | `the_search_field_never_writes_its_text_to_the_pasteboard`, now `the_search_fields_own_copy_and_cut_go_by_the_panels_rules` | the root no longer catches the field's Cut |
| 18 | `the_panel_model_debug_names_no_entry` | the model's `Debug` prints the query |
| 19 | `copies_go_through_the_clipboard_service_and_keep_the_panel_open`, `a_copy_is_cleared_after_the_time_the_settings_give` | the panel copies with no clear time (`None`) |
| 20 | `what_the_panel_says_stays_in_its_bar`, `the_panel_builds_no_notification_and_no_live_region` | a refused website also puts up a notification in the panel |
| 21 | `the_panel_builds_no_notification_and_no_live_region` | the locked panel's sentence gets an id and `Role::Status` |
| 22 | `the_auto_type_hotkey_types_nothing_while_the_panel_is_open` | the loop no longer holds Auto-Type back while the panel is open |
| 23 | `rows_for_the_same_system_are_counted_in_the_bar` | the bar counts twins only above nine, which never happens |
| 24 | `reconcile_registers_only_what_the_settings_ask_for`, `one_manager_carries_both_registrations` | `HotkeyLoop::unregister` keeps the id |
| 25 | `return_asks_before_it_signs_in_to_a_production_system` | Return runs `registry::primary_command` directly and skips the question |
| 26 | `keys_and_clicks_in_the_panel_count_as_activity` | `activity::touch` removed from the mouse-down listener |
| 27 | `the_selected_row_carries_the_bars_text_and_the_empty_group_says_what_is_missing` | every row carries the bar's sentence as its description |
| 28 | `locking_closes_the_panel_and_empties_the_model` | locking no longer forgets the search |
| 29 | `clicking_elsewhere_closes_the_panel` | the panel stays open when it loses the keyboard |
| 30 | `the_panel_model_debug_names_no_entry` | `Hit`'s `Debug` prints the kind |
| 31 | `the_panel_opens_as_a_popup_that_takes_focus` | the window is `WindowKind::Normal` |
| 32 | `quit_and_notifications_from_the_panel_go_to_the_main_window`, `no_handler_reads_the_active_window` | the lifecycle notice goes to `cx.active_window()` |
| 33 | `a_copy_is_cleared_after_the_time_the_settings_give` | the clear time taken from `AppSettings::default()` instead of the saved settings |
| 34 | `what_the_panel_says_stays_in_its_bar` | a helper in `src/app/actions.rs`, outside the folders the scan reads, puts up a notification in the main window after a copy |
| 35 | `return_and_the_button_are_the_only_ways_to_touch_id`, `touch_id_starts_only_where_listed` | the activation observer asks `confirm(PanelTrigger::ReturnKey)` and starts the unlock |
| 36 | same | the activation observer asks `confirm(PanelTrigger::Activated)` and starts the unlock with what it gets |
| 37 | `the_tick_calls_expire_if_due` | the tick no longer calls `expire_if_due` |
| 38 | `activation_takes_secure_input_once_before_the_first_key` | the buffer begins with the first key instead of when the panel becomes key |
| 39 | `an_open_but_inactive_locked_panel_holds_no_secure_input` | `PanelView::new` begins the buffer, and `ensure_buffer` no longer asks `is_window_active` |
| 40 | `a_wiped_buffer_is_replaced_while_the_panel_is_key_and_locked` | the tick wipes an expired buffer and begins no new one |
| 41 | `secure_input_is_released_while_the_dialog_is_key_and_taken_again_after` | losing key status to the dialog no longer lets go of secure input |
| 42 | `the_typed_text_becomes_the_search_only_after_opened` | `on_done` hands the text over on `Failed` too |
| 43 | `a_password_like_buffer_never_becomes_the_search` | the `is_password_like` check after `take_query` skipped |
| 44 | `the_panel_regains_key_and_focus_before_it_takes_return` | `take_key` notes the call but no longer calls `activate_window` |
| 45 | `return_waits_while_an_unlock_is_under_way` | Return and the button go for Touch ID while `kind` says `Unlocking` |
| 46 | `return_in_the_open_panel_goes_through_the_gate` | `on_primary` skips `return_accepted` |
| 47 | `the_automatic_prompt_yields_to_a_panel_attempt` | `start_automatic_biometric_unlock` no longer asks `unlock_under_way` |
| 48 | `typed_keys_show_as_dots_and_never_as_a_value`, `only_build_names_what_the_locked_panel_draws` | the field gets `aria_value` with its dots in `locked_parts`, on its way to the window |
| 49 | `closing_the_locked_panel_wipes_the_buffer` | neither way of closing wipes the buffer |
| 50 | `the_locked_panel_shows_nothing_from_a_vault` | locking keeps the model's rows (`forget` keeps `results`), and `refresh` keeps them while no vault is open |
| 51 | `the_countdown_types_nothing_when_the_panel_opened_meanwhile` | `perform_auto_type` no longer looks at the panel |
| 52 | `opening_the_panel_cancels_a_running_auto_type` | `panel::open` no longer rotates the Auto-Type context |
| 53 | `the_panel_shows_no_notes_and_no_protected_fields`, then named `the_panel_reads_no_notes_and_no_protected_fields` | `shown_fields` keeps the protected custom fields |
| 54 | `a_switched_off_shortcut_does_nothing_with_its_old_id` | the loop takes the quick access id from `QUICK_ACCESS_HOTKEY` instead of from what is registered |
| 55 | `close_window_and_quit_reach_the_main_window_from_inside_it` | Close Window and Quit run at once again, not deferred |
| 56 | `minimize_reaches_the_main_window_from_inside_it` | Minimize runs at once again |
| 57 | `a_click_outside_while_the_vault_opens_wipes_and_closes` | losing key status keeps the panel whenever `kind` says `Unlocking`, not only while its own prompt is up |
| 58 | `the_panel_key_again_during_the_prompt_takes_secure_input_back` | becoming key again no longer takes secure input back |
| 59 | `a_wiped_buffer_is_replaced_while_the_panel_is_key_and_locked` | no buffer begins while `kind` says `Unlocking` |
| 60 | `names_exactly_as_the_search_does` | the panel's copy of the rule takes any word after the client as a role |
| 61 | `a_key_calls_expire_if_due` | the key handler no longer calls `expire_if_due` |
| 62 | `a_vault_opened_another_way_gets_nothing_of_what_was_typed` | `locked_state_changed` no longer wipes the buffer when the vault opens |
| 63 | `only_build_names_what_the_locked_panel_draws` | `assemble` gives the body an id, `Role::Group` and a name |
| 64 | `typed_keys_show_as_dots_and_never_as_a_value`, `only_the_dots_show_how_much_was_typed` | `build` draws the dots as a text with an id (`Text::new`), so they get a node of their own |
| 65 | `only_the_dots_show_how_much_was_typed` | `build` gives the unlock button the dots as its description |
| 66 | `an_interrupted_prompt_is_not_asked_again_from_the_panel`, `return_and_the_button_are_the_only_ways_to_touch_id`, `the_typed_text_becomes_the_search_only_after_opened` | `on_done` calls `on_return` after `Answer::Interrupted` |
| 67 | none: `cargo check --locked --all-targets` | `on_activation` calls `start_unlock` with a token it makes itself, `Confirmed(())` (does not compile: the token's constructor is private) |
| 68 | `a_production_role_in_a_protected_field_counts_in_the_panel`, `a_production_system_the_panel_shows_as_a_web_login_asks_too` | `Hit::new` works out whether the entry is a production system from the shown fields only |
| 69 | `the_bar_names_client_and_user_only_as_signing_in_uses_them`, `the_panel_shows_no_notes_and_no_protected_fields` | the bar names the client and the user without comparing them with what signing in uses |
| 70 | `a_combo_auto_type_lets_go_of_goes_to_quick_access_in_the_same_save` | `reconcile` registers without letting go of changed shortcuts first |
| 71 | `the_field_names_the_vault_and_the_bar_mentions_the_others` | the search field labelled `tr!("a11y.search")` instead of with the vault |
| 72 | `only_build_names_what_the_locked_panel_draws` | `locked_parts` gives the unlock button the dots as its shortcut, which the design system hands to `aria_keyshortcuts` |
| 73 | `a_protected_role_never_takes_production_away_in_the_panel` | `Hit::new` works out whether the entry is a production system from the whole entry only |
| 74 | `the_open_panel_cleans_the_vault_name_as_the_locked_panel_does` | `turns_direction` without U+061C |
| 75 | `only_build_names_what_the_locked_panel_draws` | `render_locked` builds a `Switch` named after the number of characters typed, `format!("{typed} typed")` |
| 76 | `the_open_panel_cleans_the_vault_name_as_the_locked_panel_does` | `turns_direction` without U+2067 |
| 82 | `the_preview_reads_the_entry_of_the_hit_not_the_main_selection` | the preview's password copy reads the entry the main window selected |
| 83 | `preview_copies_go_through_the_service_and_keep_the_panel_open`, `the_panel_never_touches_the_pasteboard` | the copy writes with `cx.write_to_clipboard` instead of `write_secret` |
| 84 | `a_failed_website_is_said_in_the_bar_without_the_title` | the sentence for a website that did not open ends in the entry's title and host |
| 85 | `a_short_client_shows_and_ranks_as_the_launch_writes_it`, `the_bar_names_the_client_the_launch_writes`, `one_and_001_are_twins` | `SapSystem::read` takes `SAP_CLIENT` as it is |
| 86 | `a_refused_sign_in_is_said_in_the_bar_and_keeps_the_panel_open` | `sign_in` drops every launch error without a word |
| 89 | `the_ring_ticks_only_while_a_code_is_shown` | the ring's clock runs for any preview, with or without a code |
| 91 | `what_failed_goes_with_the_next_key` | the key interceptor no longer takes the line away |
| 112 | `the_panel_opens_as_a_popup_that_takes_focus`, `every_panel_is_shown_once_and_closing_it_leaves_the_main_window_alone` | GPUI shows the window as it makes it |
| 113 | `every_panel_is_shown_once_and_closing_it_leaves_the_main_window_alone` | `open` never calls `show_panel` |
| 114 | `macos_exempts_the_panel_from_hiding_before_it_shows_it` | the native code shows the window first and turns `canHide` off after |
| 115 | `a_panel_that_never_gets_the_keyboard_closes` | the panel waits for the keyboard without an end |
| 116 | `a_late_close_of_an_old_panel_leaves_the_new_one_open` | closing from inside forgets whichever panel is open |
| 117 | `the_main_window_comes_forward_when_the_panel_closes_for_it` | `show_main_window` activates only the app |
| 118 | `the_panel_waits_for_the_keyboard_again_after_the_dialog` | the wait ignores the Touch ID dialog, or its answer does not start it again |
| 119 | `the_panel_key_again_during_the_prompt_takes_secure_input_back` | keys typed while the dialog is up go into the search |
| 120 | `the_panel_key_again_during_the_prompt_takes_secure_input_back` | Escape while the dialog is up wipes the search or closes the panel |

These were made to fail when the panel got the layout described above:

| Rule | Taken out | Tests that failed |
|---|---|---|
| The window grows with the text | `panel_size` ignores the text size | `the_panel_opens_as_a_popup_that_takes_focus`, `every_card_fits_under_the_longest_title` |
| It is never larger than the display, and its origin is on whole points | each taken out on its own | `the_panel_opens_as_a_popup_that_takes_focus` |
| It is an opaque `PopUp` without a title bar | a transparent background, `WindowKind::Normal`, a title bar, each on its own | `the_panel_opens_as_a_popup_that_takes_focus` |
| The window's appearance follows the settings | the call to `set_window_appearance` | `the_windows_edges_follow_the_choice_before_the_theme_reads_the_system` |
| Everything shares its left edge | the list set in by 6 points instead of 8 | `the_edges_line_up` |
| "Clear now" only for a copy of ours | the button goes by the line, not by the copy | `clear_now_and_the_thread_go_together` |
| The copper line only for a copy of ours | `shown` runs it without asking for the copy | `the_thread_and_clear_now_go_with_the_same_frame` |
| "Copied" goes when something else is copied | the note stays | `clear_now_and_the_thread_go_together` |
| What failed stands alone | "Clipboard cleared" shows next to it | `a_failure_and_a_confirmation_replace_each_other` |
| A press outside, Command-K, typing and another result close the list | each taken out on its own | `the_list_opens_and_closes` |
| The press on "Actions" that closes the list does not open it again | the view no longer compares the two | `the_list_opens_and_closes` |
| The list goes with its entry | it stays with any selected entry | `the_list_follows_its_entry_and_goes_with_it` |
| The bar says what the list's selected row does | it names the main action of the entry | `the_bar_says_what_the_selected_row_does_and_return_does_it` |
| A row of the list and a card ask what the key asks | the question, and the refusal for 300 ms, each on its own | `no_row_gets_past_the_question`, `nothing_secret_leaves_an_unpicked_production_system_unasked`, `the_list_waits_the_same_300_ms` and others |
| One element is the active descendant | the result behind the list still claims it, or keeps the bar's sentence | `one_element_claims_to_be_the_active_descendant` |
| The button says that the list is open | the bar is built without it | `one_element_claims_to_be_the_active_descendant` |
| Escape takes one layer at a time | the wait, the list and the search, each on its own | `escape_takes_one_layer_with_each_press` and others |
| No list while locked | Command-K does not ask | `the_locked_panel_has_no_list` |
| No vault is named while the panel is locked | the vault that is being unlocked | `the_locked_panel_names_no_vault` |
| A missing file is not named | the sentence is its path | `the_locked_panel_names_no_vault`, `every_locked_case_renders_its_sentence` |
| Nothing moves between locked and open | the button's room goes with it; the locked field has a height of its own | `the_locked_field_stands_where_the_search_will` |
| The locked caret takes no room, and the placeholder has the color of the search field's | each taken out on its own | `the_locked_field_stands_where_the_search_will`, `the_placeholder_has_the_color_of_the_search` |
| The keyboard comes back to the search when "Clear now" goes | the listener for a lost focus | `the_keyboard_comes_back_when_clear_now_goes` |
| The ring's clock runs only for a code that is shown | it asks only whether the entry has one | `the_ring_ticks_only_while_a_code_is_shown` |
| The page says that a vault is being unlocked | the title of the locked state | `every_locked_case_renders_its_sentence`, `the_locked_panel_names_no_vault` |
| An entry that is no website is not called a login | the check of its address; the schemes of remote access | `the_preview_calls_only_a_website_a_login` |
| New entry comes first when no entry is selected | the rule that shows it | `without_a_result_the_list_starts_on_a_new_entry` and five more |
| A held Return does one thing | `on_primary` does not ask whether the key is held | `a_held_return_runs_one_row_and_nothing_after_it`, `a_held_return_copies_once`, `return_waits_while_an_unlock_is_under_way` and two others |
| A held Escape takes one layer | `on_close` does not ask | `a_held_escape_takes_one_layer` |
| The key counts again once it was let go | its end is not heard | `a_held_return_runs_one_row_and_nothing_after_it`, `escape_takes_one_layer_with_each_press` and 14 others |
| An answer in the Touch ID dialog ends the press, a prompt that macOS took away does not | each on its own | `the_panel_regains_key_and_focus_before_it_takes_return`; `the_typed_text_becomes_the_search_only_after_opened` |
| The second half of a double click copies nothing | the cards take it | `a_double_click_on_a_row_copies_what_the_row_says` |
| Return on a card or a button presses that one | `on_primary` takes it for the entry; the bar still names the main action | `return_presses_the_card_or_button_that_has_the_keyboard` |
| A row runs only for the entry it was drawn for | a click does not compare the two | `a_click_on_a_row_means_the_entry_it_was_drawn_for` |
| An entry that takes the place of another starts the 300 ms again | the time goes on | `an_entry_that_takes_the_place_of_another_starts_the_time_again` |
| What just happened is never cut | the status gives way with the action | `what_just_happened_is_never_cut`, `news_stays_whole_and_the_action_gives_way` |
| Rows that read the same say what tells them apart | they do not | `rows_that_read_the_same_say_what_tells_them_apart` |
| What failed and what just happened are read out | the node is not live; it has a name in place of a value; each of the two is only drawn | `what_failed_and_what_just_happened_are_read_out`, `a_notice_on_a_page_is_the_one_of_the_bar`, `a_failed_unlock_is_read_out`, `what_the_panel_says_stays_in_its_bar` |
| An address keeps the person | the rule on the row, on the card and in the bar | `an_address_in_the_second_line_loses_its_end`, `an_address_keeps_the_person_on_the_row_the_card_and_in_the_bar` |
| In the bar a title gives way, the system, the client and the user do not | the title does not; it does from its first letter on | `the_bar_names_the_title_when_two_customers_share_a_system`, `an_address_keeps_the_person_on_the_row_the_card_and_in_the_bar` |
| What can be read later is not pushed out by a long title, and never shows in part | the action shrinks no sooner than the note, or only a million times sooner; a note that wrapped is not moved out of the line | `a_long_title_gives_way_before_a_note`, `the_bar_names_the_title_when_two_customers_share_a_system` |
| The bar repeats no button while locked, and opens FerrisPass next to Touch ID | the offer stands in every state; it is not drawn | `every_locked_case_renders_its_sentence`, `the_bar_of_the_locked_panel_opens_ferrispass` |
| The Touch ID dialog names no vault | the file's name, as from the main window | `the_panel_prompt_names_no_vault` |
| The page of a vault being unlocked says two different things | the title again under the title | `every_locked_case_renders_its_sentence`, `the_locked_panel_names_no_vault` |
| A row says the role in a word, in ochre for production only, next to its keys | the letters; nothing; ochre on the selected row only; higher than the keys | `a_row_says_the_role_of_a_system_in_a_word`, `a_row_is_named_after_the_pattern_and_never_by_the_letters_prd`, `the_role_is_a_word_at_the_end_of_the_row` |
| An entry with nothing but a text is a note, and only a login with a website has the globe | a field of its own does not count; the glyph of a note; the globe for every other entry | `only_an_entry_with_nothing_but_a_text_is_a_note` |
| The page without a match hides its buttons behind the action list | they stay | `an_empty_page_hides_its_buttons_behind_the_action_list` |
| A list that goes on shows half a row | it is as high as its room | `a_long_list_stays_in_its_place_and_scrolls` |

These came with the question before a production system and a review of the layout:

| Rule | Taken out | Tests that failed |
|---|---|---|
| Signing in to a production system always asks | it asks only while nobody picked the row | `signing_in_to_a_production_system_always_asks`, `return_asks_before_it_signs_in_to_a_production_system` and ten others |
| From an empty search a copy, and whatever Return does, ask on a production system nobody picked | neither does; Return asks only before what touches a secret | `every_secret_command_asks_on_a_production_system_nobody_picked`, `every_main_action_on_an_unpicked_production_system_asks_first`, `nothing_secret_leaves_an_unpicked_production_system_unasked` and others |
| Only a production system is asked about | every entry is | `only_a_production_system_is_asked_about` and 13 others |
| A confirmed sign-in asks no more until its vault locks | the answer is not kept; it stays when all vaults lock; it stays when its vault locks while another one is open | `a_sign_in_is_asked_about_once_until_the_vault_locks`, `what_was_confirmed_goes_with_the_vault_it_is_in`, `return_asks_before_it_signs_in_to_a_production_system` |
| An answer counts 300 ms after the question was drawn | at once; from the press that asked; without word from the paint pass there is no answer at all | `the_answer_counts_300_ms_after_the_question_is_drawn`, `a_click_on_a_card_asks_and_a_second_one_answers`, `a_question_takes_its_answer_after_300_ms_on_the_screen` |
| Only the same press on the same entry is an answer | any press is | `a_question_takes_its_answer_after_300_ms_on_the_screen` |
| A held key answers nothing | Return and the copy keys do not ask AppKit, each on its own | `a_return_held_from_before_the_panel_asks_nothing`; `a_held_key_does_not_answer_its_own_question` |
| Anything else takes the question back | Tab; Escape; a change of the vault; a click on the row; closing the panel; the action list, each on its own | `whatever_else_happens_takes_the_question_back` |
| The answer picks the row | it does not | `the_same_copy_key_again_copies_and_picks_the_row` |
| A question about a row of the action list stays with that row | the arrows stay where they were; an arrow key leaves the question | `a_row_on_an_unpicked_production_system_asks_first` |
| An entry that a sync makes a production system is not picked | the earlier pick counts | `an_entry_that_becomes_production_is_asked_about` |
| The question is never cut and is read out at once | it gives way with what it is about; its node is not live | `a_question_stays_whole_and_what_it_is_about_gives_way`; `the_question_names_the_system_and_the_user`, `the_same_words_are_read_out_again` |
| While the bar asks, the system stays readable | it is named as in the action, with the word for the client; the user name does not give way as a whole | `the_system_stays_readable_next_to_clear_now`, `the_question_names_the_system_and_the_user` |
| The log does not say what a question is about | the words are in the `Debug` output | `the_log_does_not_say_what_a_question_is_about` |
| A press that came too early is answered | the words for a copy stand there for every command | `the_list_waits_the_same_300_ms`, `a_changed_entry_starts_the_time_again_for_a_website_too` |
| The keyboard stays on a card until a key selects a row | each change in the panel takes it back to the search; no key does | `the_keyboard_stays_on_a_card_whatever_the_panel_says`; `the_keys_that_select_bring_the_keyboard_back` |
| Nothing of a vault stays that is closed or gone | the entries stay when the panel closes; the panel stays open for the next vault | `a_closed_panel_keeps_the_search_and_no_entry`; `another_vault_in_its_place_closes_the_panel` |
| A row of the action list runs the command it names, and a connection in protected fields is no row | the row for Sign in opens the website; the entry counts as an SAP system in the command table; a connection counts on a row that shows no system | `return_runs_the_main_action_of_the_kind` and 18 others; `the_row_of_return_goes_by_what_the_panel_shows`; `a_connection_in_protected_fields_is_no_row` |
| The locked panel starts no new entry | Command-N does | `the_locked_panel_answers_only_the_keys_it_has` |
| The bar names the system in front of a title that does not begin with it | the title alone | `the_bar_names_the_title_when_two_customers_share_a_system` |
| The ring of the one-time code rests behind the action list | it goes on | `the_ring_of_the_code_rests_behind_the_list` |
| The press that closes the action list clears nothing | "Clear now" and the thread do not ask, each on its own | `the_click_that_closes_the_list_keeps_the_copy` |
| A row that changed starts the 300 ms again, also for a website | only another entry does | `a_changed_entry_starts_the_time_again_for_a_website_too` |
| What failed closes the action list and stays while the key is held | the list stays open; a repeat clears it | `a_row_whose_value_is_gone_closes_the_list`; `a_held_return_leaves_what_failed_in_the_bar` |
| Folders whose names differ in spaces alone tell nothing apart | the spaces count | `rows_that_read_the_same_say_what_tells_them_apart` |
| A password in an address does not show | slashes in front are not counted; a backslash ends every address | `an_address_is_shown_without_a_password_in_it`, `an_address_shows_its_host_apart` |
| The second half of a double click on a row copies nothing, and a second click on a card does | the click on the row is forgotten; a card takes the first click only | `a_double_click_on_a_row_copies_what_the_row_says`; `the_second_click_copies_when_the_first_came_too_early` |
| News never lies over the buttons of the bar | it does not give way | `news_never_lies_over_the_buttons` |
| The same words are read out again when they come again | the node keeps its id | `the_same_words_are_read_out_again` |
| A page without room scrolls from its top, with its buttons under each other | it does not scroll; it stays in the middle; the buttons stay in one line | `a_page_without_room_scrolls_and_loses_nothing` |
| The panel stays clear of the menu bar and the Dock | it goes by the whole display | `the_panel_opens_as_a_popup_that_takes_focus` |
| The locked panel says what became of typed text, and nothing when there was none | text lost to a refused secure input; text that ran out, found by a key; an unlock without a search, each on its own | `text_lost_to_a_refused_secure_input_is_said`; `a_key_after_30_seconds_says_that_the_text_is_gone`; `an_unlock_without_a_search_is_no_search` |
| The field of the locked panel says that FerrisPass is locked | it has no description | `the_field_says_that_ferrispass_is_locked` |
| A click counts from when the button went down, on a card and on a row of the action list | from when it is let go, each on its own; the right button counts too | `a_click_counts_from_when_the_button_went_down` |
| A double click that began while the action list was open does nothing on what is under it | only its first half does nothing | `the_click_that_closes_the_list_copies_nothing`, `the_click_that_closes_the_list_keeps_the_copy`, `a_double_click_on_a_row_copies_what_the_row_says` |
| A press by VoiceOver counts from when it comes, and the bar asks for a click | it counts from the last key; the bar asks for Return | `a_press_by_voiceover_counts_from_when_it_comes` |
| A question about a card goes when the keyboard goes back to the search, and one that a click answers stays | it stays; both go | `a_question_about_a_card_goes_when_the_keyboard_leaves_it`; `a_click_on_a_card_asks_and_a_second_one_answers` |
| Return on a page without a match goes on in the next vault, with the same search | it runs the main action, of which there is none | `return_goes_on_in_the_other_vaults` and others |
| A row counts only once it was there for 300 ms, and one press takes one | `may_go_on` is always true | `one_press_goes_one_vault_further`; `another_row_has_to_be_seen_first` |
| An entry that is not saved keeps its vault in front | `an_entry_waits` is always false | `an_entry_that_is_not_saved_is_never_lost` |
| The name of a folder that is being written stays in its vault | the vault changes without `keeps_what_is_written`; what that says is not heard, each on its own | `the_name_of_a_folder_goes_into_its_own_vault`; `a_name_the_vault_does_not_take_keeps_it_in_front` |
| What failed goes with its entry | it stays when the entry is gone | `what_failed_goes_with_its_entry` |
| The field names the vault that is searched while there are others | the placeholder is set once | `return_goes_on_in_the_other_vaults` |

The first version took the agents about 18 hours, including review and fixes.
