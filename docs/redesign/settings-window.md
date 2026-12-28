# The settings window

The settings are a window of their own: 800 by 660 points, the pages on the left, the options of one page on a sheet at the right.

| Where | What |
|---|---|
| `src/ui/windows/settings/` | the window: the sidebar, the four kinds of pages, and what unfolds in a row |
| `src/ui/ds/components/settings/` | the parts the pages are made of, each in every state in the design gallery |
| `src/ui/vm/settings/` | what the pages say, see [app-settings.md](app-settings.md) and [vault-settings.md](vault-settings.md) |
| `src/app/actions.rs` | ⌘, and ⌘1 to ⌘9, and which window ⌘W and ⌘M are about |

## The window

- There is one. ⌘, brings it back to the front on the page it had. A command about the sync opens it on the page of the vault.
- An option applies at once, in the main window too. ⌘W closes the settings, asks nothing and locks nothing.
- The vaults stand by name, as in the main window, also under Touch ID, so unlocking one moves none of them.
- ⌘1 to ⌘9 go to the pages from the top. ⌘L locks, as in the main window.
- Theme, text size and the density of the list are drawn as they are chosen, in every window that is open.
- With large text the window is larger in the same proportion, so there is the same room for the words. It is never larger than the room between the menu bar and the Dock. A page that is higher than the window scrolls.
- Something moves only after a click on it, in the window in front. A key, another window in front and Reduce Motion end it at once.
- Unlocking happens in the main window. The settings bring it forward, or open it beside the window of the first start. An entry there that is not saved holds that up, and the main window says so.
- A sign-in and the first copy of a vault have a window of their own, see [connecting.md](connecting.md). It opens over the settings, which stay as they are behind it. While it is open, the row about the sync says so and leads back to it.
- The red button of the main window works while that lies behind the settings, and ⌘Q works from here. If something holds either of them up, the main window comes forward and says what.
- Keys, clicks and scrolling here count for the auto-lock like those in the main window.
- A change that did not reach the disk is said on every page until one did.

## What unfolds in a row

A password, a question and the list of orders unfold in the row they are about, one at a time. Escape folds them and gives the keyboard back to the button that opened them. It never closes the window. Another page, a lock, and the end of what the row is about fold them too.

- An answer counts for the vault that was asked about, and only while that question is on the page. The second click of a double click, or a press on a page that has just changed, does nothing.
- A key that is held down acts once. Escape that says why an order is refused doesn't go on and throw it away, and the Return that turns Touch ID on doesn't turn it off again.
- A press belongs to the button it began on. When "Check now" becomes "Restart now" under a finger that is down, nothing is pressed.
- An order that is changed in another place shows in the open field. Nobody writes an old one back by leaving it.
- Why something was refused stays under its row for as long as it is so.
- The keyboard begins on the answer that changes nothing, and that one shows its ring. A second Return takes the question back, as Escape does.
- The question whether to accept a slower unlock has two answers that both change something. The one that leaves everything as it is stands out.
- A row that grows stays in view, and Tab brings the row it goes to into view. In a row that is higher than the page nobody is taken back to its top.
- A button that is away while its work runs, such as "Sync now", has the keyboard again when it is back, unless somebody has gone elsewhere meanwhile.

## Passwords

The fields for a master password belong to the window, so there is one place where they are wiped, and every way out of a step goes through it. Using another row and minimizing the window are ways out too. Behind another window the password stays, because somebody may be looking it up there, but what was made visible is covered at once. While one of them has the keyboard and the window is in front, macOS keeps the keys from other programs. If macOS refuses that, the page says so.

The button of such a step is copper once all of its fields have something. Before that it is gray, and VoiceOver and the tooltip say why. A press on it, or Return in an empty field, says under the first empty field what is missing.

A wrong password stays in its field, selected, so the next key begins anew. The new master password is judged as in the first start. One that is easy to guess is refused, with the reason and with what helps.

The page of a vault has a row that prints its emergency sheet, with the words of the first start. The password is written on the sheet by hand, so this works for a locked vault too. A vault that opens with its key file alone has no such row, and for one that needs both the row says that the sheet doesn't mention the key file. FerrisPass doesn't know whether there is a sheet with the old password. So after a change the row above it says that such a sheet no longer unlocks the vault.

## Not in it yet

- Members of a shared vault. What to do when somebody leaves is in the main window ([security-page.md](security-page.md)).

## To check on a Mac

1. ⌘, from the main window, from quick access and from the menu bar, also while FerrisPass is hidden.
2. The red button and ⌘W close the settings and leave the vault open. The next ⌘W locks.
3. Change the text size: the window grows, and its three buttons stay in their place. Do it with the window at the lower edge of the display and at the right one: afterwards all of it is there, beside the Dock.
4. The window on a small and on a second display.
5. VoiceOver through each page: the title, the names and values of the switches and picks, what unfolds, and an error at its field.
6. Type a master password while another program watches the keys.
7. "Show in Finder" for the file of the vault and for the key file.
8. Reduce Motion: what unfolds is there at once.
9. Print the emergency sheet of a locked and of an unlocked vault: the dialog comes up on the settings window, also when it is cancelled and opened again, and does nothing when the button is pressed twice. Nor does it come up when another app, the main window or a lock comes first, or the settings go to the Dock.
10. The list in its compact setting, with both text sizes.
11. Type a master password, show it with the eye, and go to another app: it is covered when you come back. Minimize the window with ⌘M and with the yellow button: the field is gone when it comes back. After ⌘M the picture in the Dock doesn't show the password either. After the yellow button it can, because macOS says so only when the picture is taken.
12. Hold Return on the right master password for Touch ID: the switch stays on.
