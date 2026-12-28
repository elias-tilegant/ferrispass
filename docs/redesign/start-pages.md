# The pages of the first start

The window that comes up while FerrisPass knows no vault. It draws what [first-start.md](first-start.md) decides.

## The window

A ground in the green of the app with one sheet of paper that comes up from below. What a page is about stands on the ground: Ferris, the emergency sheet, the code for the browser, the keys of the shortcut. A page that asks for work has none of that, and its sheet reaches nearly to the top. The main action is at the same height on every page, with the quiet verbs under it.

The window is 460 by 580 points at text size 13, grows with the text size, and cannot be resized. On a display with less room between the menu bar and the Dock it is as high as that room. Then the air above a picture goes first, and Ferris' chest goes down behind the sheet.

A page that needs more room than it has gives away in this order, all in one layout: the green part, as far as what stands on it stays whole; the air over the title; the air between the parts, around each fact and each step too; the height of the five tiles. Only then does it scroll. On the welcome Ferris goes up with the page, and the page about the emergency sheet goes up over that sheet. Whoever sees such a page sees that it goes on: its lower edge cuts a line. Where it would be between two parts in a very low window, the page keeps the air over its title. The words to write down, the sizes of the text and the main action stay as they are. The error under a field takes its room the same way, so the field moves up by that air and no more, unless the page has to scroll to show the error.

The window closes like any other. Closing it wipes what was typed, and the next one begins at the welcome.

| Part | What it is for |
|---|---|
| `StartFrame`, `Stage` | the ground, the sheet, the four dots and the way back |
| `StartPage`, `Hint` | title, sentence, content, main action; a line that says what is good, what to look at twice and what was wrong |
| `Door`, `Ways` | the welcome |
| `Choices`, `VaultRows` | one of several places, one of several vaults |
| `WordTiles`, `WordSlots`, `WrittenPassword` | the five words to read, to type and to copy down, and the same for a password of your own |
| `Slip` | the emergency sheet, looking out behind the page |
| `CodeKeys`, `BigKeys`, `BigChest` | the code for Microsoft and the shortcut, as keys, and the chest of the menu bar in the place of a shortcut |
| `StartFacts`, `Letter`, `StartRow`, `WaitingLine`, `LargeField`, `DropArea` | what the rest needs |

They are in `src/ui/ds/components/start/`, and the design gallery shows every page made of them. The window is in `src/ui/windows/start/`.

## What it promises

- Return is the main action. On the welcome it does nothing, because nothing is chosen there. Escape goes one page back and never closes the window. While the password is open on the page with the sheet, Escape covers it. A key that is held down counts once, and does nothing on the page it led to.
- There is no way back once a vault exists.
- The title and the main action are always in the window. What is between them scrolls where it has no room, with a fade at its lower edge. Tab scrolls to where it leads and an arrow to what it chose. What went wrong scrolls into view, before anything else, and no fade lies over it. The list of the vaults scrolls on its own.
- While a password is open to be copied down, "Hide" stands right under the title. The page goes to its top when it opens, so "Hide" is in view at every size of the window and the text, also for somebody who had scrolled down to "Show".
- A password of your own to copy down stands between the bar and the sheet and is never behind them. Up to 200 characters it is there as a whole, smaller from 81 on. A longer one scrolls, with the same fade. A word that is too long for its field shows its end, where the caret is.
- A password is in a field only while its page is on the screen. The fields are emptied when the page changes, when the Mac locks and when the window closes. The lock screen of a file begins anew at every lock and for every file, also for the same one again: the field is empty and covered, and nothing is left of earlier tries or of a key file. A repeated password is gone as soon as it was right.
- Other programs don't see the keys while the caret is in a field for a secret: the password of a file, a password of your own and its repeat, and the five words. That ends with the page, with a lock, with the window, and while another app is in front. If macOS refuses, the page says so. It is on for a new vault because it is on for the lock screen: what cannot be typed with it could not be typed there either, and somebody would lock themselves out.
- On the lock screen the caret, this protection and Return belong to the field only while it is on the page. It is not there while a file is on its way, opens, or cannot be opened, nor under another file that is held over the window.
- A file that is held over the window takes the place of the page. Nothing of the page is left for Tab and VoiceOver, and afterwards the caret is where it was.
- A cost that needs a yes is allowed only after the question was on the screen, in a window in front.
- The answer of a dialog counts for what it was opened for. If there was a lock in between, another file or another page, it does nothing, also when somebody has come back to the same page since. A key file counts only while the page asks for a password. The print dialog does not come up when the page is another one by then. The PDF is different: it is written wherever somebody chose, also if the window is gone by then, because it holds no secret and would be missing otherwise.
- The key file that goes with a password is named on the page, whether somebody chose it or it lies beside the vault, and it can be left out. A wrong password does not change it.
- The five words are typed into fields of our own. The fields of the Kit would keep a second copy of them with a history to undo. Nothing can be pasted into ours, and macOS gets no text back out of them. Accents from two keys work. Whether an input method or dictation does is up to macOS while it keeps the keys from other programs. It is the same on the lock screen, so what works here works there.
- VoiceOver gets a password only while it is shown and while VoiceOver runs. The words are one text. A new page says its title, and what went wrong with a password is said at once. A word with a tick says that it is right. The arrows take VoiceOver along through the places and the vaults.
- The browser opens once, after "Sign in with the browser" was pressed.
- Nothing moves after a key, with Reduce Motion, next to an error, or in a window that is not in front.
- When the first start is over, the main window opens first and this one goes after it.
- ⌘L locks, ⌘, opens the settings, and ⌘M is for the window in front, as everywhere. ⌘M covers the words and every password first, so that the picture in the Dock has none. The words come back with the window, a password with its eye.
- A second ⌘Q loses changes that could not be saved. This window shows no notices, so the main window opens beside it and says so at the first one.
- If the master password is changed in the settings while the page with the sheet is up, the one there was to copy down is gone, and the page says why.
- If the vault is removed in the settings while one of the last two pages is up, that is the end of the first start: the main window takes over, or the welcome if there is no vault left. The page with the sheet stays until somebody leaves it, because the file is still there and its words are nowhere else. While its password is asked for, the pages go back by one: the password would put the vault on the list again. A new vault that was removed before the window for it is done stays away, and the main window keeps what it has.
- If the shortcut could not be set up or is switched off, "Another shortcut…" opens the settings where it is chosen. The new one can be tried here at once. Without a shortcut the chest of the menu bar stands on the ground, and without both the sheet reaches nearly to the top, as on a page that has no picture.
- What somebody changes in the settings beside this window counts here too: the size of the text, the shortcut, the icon in the menu bar, Touch ID.

The password for a file that exists is asked for by the rules of the lock screen and opened by the same code, `src/app/unlock/password.rs`. There is no Touch ID on this page, since nothing is stored for a file that was never opened here.

A file from the Finder goes to this window until there is a vault, and it opens the window if there is none. After that the main window opens beside it, and the last pages stay until somebody has read them.

While a file is on its way from iCloud Drive or waits for its password here, somebody can go on in the main window. Another vault there, or an entry, which ends the download, stays. The page goes back to where a file is chosen, and does not wait for one that nobody fetches any more. It goes back as well if the file cannot be asked for right now, because a lock still waits for the save of another vault. A file that is open in the main window already goes on to the last pages. A sign-in or a download that fails in the main window changes nothing on the lock screen of a file that is on this Mac.

Closing the last window locks. An entry in the main window that is not saved yet does not hold this one back. The button at the end does wait for it if it is in another vault, since that vault leaves the screen: the main window comes to the front and asks, and with the answer the first start goes on by itself.

Questions of the main window, such as the one about a file that another program changed, do not open while this is the only window. If the last change of a vault could not be saved before a lock, the last page leads to the main window, which says so and helps.

## One more vault

"New vault…" and "Join a shared vault…" stand in the plus over the vaults and in the switcher (⌘O) of the new main window. Both open this window in front of the main one, on the page with the name and the place, or on the page for the link. It is called "Add vault" then, because the Dock, the menu "Window" and VoiceOver have only the name to tell the two apart. The pages, their order and what they wipe are the same. There is no welcome and there are no pages about the shortcut and the login. The four dots never counted those, so they are right here too.

What the pages are for is a value, `Purpose` in `src/app/start/purpose.rs`. It says where they begin, what is before the first page and what comes after the vault. Signing in again for a vault that is there would be a third one, with that vault in it.

- Nothing changes in the main window until the last page is done: not the vault, not what is open over it, not what somebody has typed. The new vault is unlocked behind the one in front and stands on the list behind it. A shared vault has its lock screen here, and the one of the main window is not touched.
- Then the main window goes to the new vault, and the other one stays unlocked. If somebody is in the middle of something there, it stays: an entry that is not saved, a folder that gets a name, a question about two versions or about a save that failed. A notice says that the vault is ready and that ⌘O leads to it. About a shared vault that was on this Mac before it says only that, because it may be locked. While a lock waits for a save there is no notice, because ⌘O leads nowhere then. If the vault is in front already, there is none either.
- The page with the emergency sheet is the last one. Ferris is glad in the empty vault, by the rules he has there.
- The way back on the first page is called "Cancel". It closes the window, and so do Escape and ⌘W. The main window has the keyboard then. Closing it on the page with the sheet leads to the new vault, because there is one by then.
- A lock wipes and closes it, on every page and for every reason, also when the lock comes by itself, and also while no vault is unlocked. It does not bring FerrisPass in front of another app, not even to open the main window. If the main window was closed, it stays closed. If the vault was just being made, it is on the list, locked. A lock that comes between the menu item and the window keeps the window away, also one that asks about an entry first.
- ⌘L locks everything from here as well. If the main window has an entry that is not saved, it comes forward and asks about it first. The pages do not wait for the answer: they are wiped and closed at once, wherever the lock was asked for.
- ⌘, opens the settings in their own window. This window stays.
- A second request brings the same window to the front. It changes to the other way only if nobody has typed or chosen anything.
- Quitting and the restart for an update ask the main window. If that has an entry that is not saved, it comes forward and asks about it, and does what was wanted after the answer.
- A file belongs to the main window, wherever it is dropped, and what was typed here stays.
- A new file never takes the place of another vault, also if no file is there. `Places` in `src/app/start/places.rs` answers that for all of them: a vault that is made, one that is joined, the copy on this Mac of one in iCloud Drive, and a file from iCloud Drive that is opened. An unlocked vault holds its place because its next save writes there. A connected one holds it because its connection is found by the path. One in iCloud Drive holds two places, the copy and the file there. A vault that was moved in iCloud Drive holds the old place until the next sync, because macOS looks there first.
- Two paths are the same if macOS takes them for the same: capital and small letters, "ü" in one or in two characters, and folders that are reached through a link, also if the folder is not there at the moment.
- The page of the place says why it does not go on. The others take the next free name, with a number after it. This is asked again right before a new vault is made, and it is made only if the place is still free.
- A vault that is on this Mac already is not fetched again. That is also so if its file is gone while it is unlocked, while it is being unlocked, or while a lock waits for its save. The main window shows it, or asks for its password.
- If the copy is gone and the vault is locked, it is fetched again. A copy that was in the folder of FerrisPass comes back to its old place, with a new record and nothing of the old one. A copy that was somewhere else keeps its record, because its disk may only be unplugged, and the new one goes into the folder.
- The name is filled in only if no vault has it yet.

## Different from the design

- The welcome has three ways and not four. "Move from another app" waits for the import.
- "Show" on the last page opens Quick Access, which is what a click on the menu bar icon does.
- When FerrisPass opens at login and there is no vault, no window comes up.
- The shortcut of Quick Access works from the beginning and not only from the last page on. As the icon in the menu bar does, it opens the panel, which says that FerrisPass isn't set up yet and leads to this window.
- The first page of one more vault says "a vault of its own next to …" and not "a second vault", because it may be the third.

## Still open

- After a vault was removed in the settings, the main window or the welcome comes up in front of them.
- ⌘M covers the words and the passwords, but a copy that waits for the next one-time code goes on waiting.
- Closing the main window hides the first start as well.
- "Install Command ferrispass-cli…" in the menu says in the main window what came of it, so nobody sees that while this is the only window. The settings have a row for the command once it is installed, but do not say why it was not.

## Left to check on a Mac

- the place of the red, yellow and green buttons beside "Back" at every text size;
- VoiceOver through a whole new vault, and with the code for Microsoft;
- accents, a German and a US layout, and an input method such as the Japanese one, in the five fields, for a password of your own and for its repeat, and afterwards the same password on the lock screen of the main window. If something types there and not here, or the other way round, that is a way to be locked out;
- dictation in the same fields: it may do nothing, but it must not type something wrong;
- other programs see nothing of what is typed on these pages, and keys work everywhere again after each of them, after ⌘L, and after the window was closed;
- the shortcut on the last page, pressed in another app;
- a file dragged onto the window from the Finder, and dragged away again;
- the dialogs for a folder, a file and the PDF, cancelled and answered;
- the print dialog comes down on this window while the main window is open and in front;
- a file opened in the Finder after the window was closed, and after a login without a window;
- the picture in the Dock after ⌘M while the words, a password of your own or a typed word are on the page, and the same in the main window with a shown password: there is none on it. After the yellow button, and after a double click on the upper edge if macOS is set to minimize then, it can be there, because FerrisPass learns of those only afterwards;
- VoiceOver switched on and off with Cmd+F5 while the words are on the page;
- an external display with another scale;
- another text size chosen in the settings while this window is open: its size, its place and the three buttons;
- ⌘Q here while a change cannot be saved: the main window comes up beside this one and says so;
- a small display, such as 1024 by 640, with the Dock at the bottom and the larger text;
- one more vault: the window in front of a main window that is on a second display, that fills the screen, and that is near the edge;
- after one more vault the keyboard is in the main window, and after a lock by itself another app keeps it;
- a file from the Finder dropped on either window right after something was typed there.
