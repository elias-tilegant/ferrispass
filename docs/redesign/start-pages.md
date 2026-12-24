# The pages of the first start

The window that comes up while FerrisPass knows no vault. It draws what [first-start.md](first-start.md) decides. For now it is behind the switch of the new main window: a debug build with `FERRISPASS_NEW_WINDOW=1` shows it, and a release build keeps the old welcome.

## The window

A ground in the green of the app with one sheet of paper that comes up from below. What a page is about stands on the ground: Ferris, the emergency sheet, the code for the browser, the keys of the shortcut. A page that asks for work has none of that, and its sheet reaches nearly to the top. The main action is at the same height on every page, with the quiet verbs under it.

The window is 460 by 580 points at text size 13, grows with the text size, and cannot be resized. It closes like any other. Closing it wipes what was typed, and the next one begins at the welcome.

| Part | What it is for |
|---|---|
| `StartFrame`, `Stage` | the ground, the sheet, the four dots and the way back |
| `StartPage`, `Hint` | title, sentence, content, main action; a line that says what is good, what to look at twice and what was wrong |
| `Door`, `Ways` | the welcome |
| `Choices`, `VaultRows` | one of several places, one of several vaults |
| `WordTiles`, `WordSlots`, `WrittenPassword` | the five words to read, to type and to copy down, and the same for an own password |
| `Slip` | the emergency sheet, looking out behind the page |
| `CodeKeys`, `BigKeys` | the code for Microsoft and the shortcut, as keys |
| `StartFacts`, `Letter`, `StartRow`, `WaitingLine`, `LargeField`, `DropArea` | what the rest needs |

They are in `src/ui/ds/components/start/`, and the design gallery shows every page made of them. The window is in `src/ui/windows/start/`.

## What it promises

- Return is the main action. On the welcome it does nothing, because nothing is chosen there. Escape goes one page back and never closes the window. A key that is held down counts once.
- There is no way back once a vault exists.
- A password is in a field only while its page is on the screen. The fields are emptied when the page changes, when the Mac locks and when the window closes.
- The five words are typed into fields of our own. The fields of the Kit would keep a second copy of them with a history to undo. Nothing can be pasted into ours, and macOS gets no text back out of them. Accents and input methods work.
- VoiceOver gets a password only while it is shown and while VoiceOver runs. The words are one text. A new page says its title, and what went wrong with a password is said at once.
- The browser opens once, after "Sign in with the browser" was pressed.
- Nothing moves after a key, with Reduce Motion, next to an error, or in a window that is not in front.
- When the first start is over, the main window opens first and this one goes after it.

The password for a file that exists is asked for by the rules of the lock screen and opened by the same code, `src/app/unlock/password.rs`, which the old window uses too. There is no Touch ID on this page, since nothing is stored for a file that was never opened here.

A file from the Finder goes to this window until there is a vault. After that the main window opens beside it, and the last pages stay until somebody has read them.

## Different from the design

- The welcome has three ways and not four. "Move from another app" waits for the import.
- "Show" on the last page opens Quick Access, which is what a click on the menu bar icon does.
- The last page has no verb for another shortcut, because there is no page to go to yet.
- When FerrisPass opens at login and there is no vault, no window comes up.

## Left to check on a Mac

- the place of the red, yellow and green buttons beside "Back" at every text size;
- VoiceOver through a whole new vault, and with the code for Microsoft;
- dead keys, dictation and an input method in the five fields;
- other programs do not see the password for an existing file, and keys work everywhere again after it;
- the shortcut on the last page, pressed in another app;
- a file dragged onto the window from the Finder, and dragged away again;
- the dialogs for a folder, a file and the PDF, cancelled and answered;
- an external display with another scale.
