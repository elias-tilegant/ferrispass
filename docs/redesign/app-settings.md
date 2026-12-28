# What the settings of the app need

The new settings window has three pages that are about the app and not about a vault: General, Locking and copying, and Quick Access. This is what stands under them. How they are drawn is in [settings-window.md](settings-window.md). The old settings window works as before, except that its texts name the shortcut that is set.

| Where | What |
|---|---|
| `src/ui/vm/settings/` | the rows, sentences, choices and states of the three pages, without drawing |
| `src/app/shortcuts.rs`, `src/app/services/shortcuts.rs` | which shortcuts are taken, and the two fields that record one |
| `src/app/services/system_state.rs` | what macOS says about opening at login and about typing into other apps |
| `src/app/services/terminal_command.rs` | the command for Terminal |
| `src/update/last_look.rs`, `src/app/state/updates.rs` | when FerrisPass last looked for updates, and what failed |
| `src/platform/keyboard.rs`, `src/platform/login_item.rs` | the two new modules that call macOS |
| `locales/app_settings.yml` | the words, in English and German |

A page reads its `Facts` from the app and makes the rows of them with `page()`. `vm::settings::watch` draws a window again when any of it changes.

The first start has its own words for the shortcut and for opening at login. It asks the same functions: `shortcuts::ask_to_try`, `field` and `page_closed`, and `login_item::is_available` and `system_state::set_login_item`.

## Shortcuts

Both global shortcuts can be any keys now. The one that opens quick access can be taken away; the one for typing in has a switch.

- Two of ⌘, ⌥ and ⌃ and one more key are fine. So is ⇧ with ⌘ or ⌃, unless most apps use it. F1 to F19 need one of the three.
- What a key types comes from the layout in use. On a German keyboard ⌥L is refused because it types an @, and the sentence says so.
- The shortcuts of macOS and those of FerrisPass's own windows are refused too. What macOS uses together with 🌐 does not count, since no shortcut here can have that key.
- The advice in a refusal is checked: whatever it says to add leads to a shortcut that is taken.
- A new shortcut is registered at once. If macOS refuses it, the one from before works on and the settings still name it.
- macOS does not say whether another app is faster. So a new shortcut asks to be tried, and "worked" stands there only after it came through. Nothing says that a shortcut is free.
- While a field listens, the two shortcuts of FerrisPass are keys like any other and are not carried out. That goes for a press that is still on its way when the field stops.
- A lock ends the recording, and so does another vault. The lock does that itself and not the page, because the same window asks for the master password next and the field would swallow it.

A settings file from before means what it meant: without the new field the shortcut is ⌃⌥⌘P, and a shortcut that would be refused today keeps working.

## Opening at login

FerrisPass asks macOS (`SMAppService`) and writes nothing down itself, since people change the same thing in System Settings. The switch shows what macOS says after the request. Where macOS wants an approval first, the row says so and leads to System Settings.

Opened at login, FerrisPass shows no window and asks for nothing. Its main window exists and is hidden, as after ⌘W, so the shortcuts, the menu bar icon and the Dock work. The vaults are locked.

A copy that is not an installed app has no such row.

## The way back without icon and shortcut

FerrisPass keeps its place in the Dock whatever is switched off. A click there opens the main window, and the Window menu has "Quick Access". The row of the icon says this once neither the icon nor a shortcut is left, and "Open at login" then no longer promises quick access.

## Updates

`last-update-look.json` in the folder of the settings holds the time of the last look that came through and the newest version it heard of. "There was nothing newer" is said only from that, and only if that version is not newer than the one that runs. A look that failed is not written down.

A failed look and a failed install are two states. "Try again" repeats the one that failed. A release that changed since somebody chose to install it is looked up again and shown again first. A failed install says which version is still there, except in the one case where FerrisPass does not know: then it says where the copy of the old app is. That stays until FerrisPass starts again, without "Try again" and without another look, since either would take the path away.

## The command for Terminal

The app menu has "Install Command ferrispass-cli …" until it is installed. Then the settings have a row to remove it. The checks are the ones from before: nothing that is not FerrisPass's own link is replaced or removed, and that is checked again with the rights of an administrator. The work runs in the background while macOS asks for the password. Cancelling says nothing.

## Locking, copying, typing

- Locking is one sentence made of two settings, `auto_lock_secs` and `mac_idle_lock_secs`. Changing the place keeps the time as near as it can be and never switches the lock off.
- Closing the main window locks, and `lock_on_close` switches that off. A settings file without the field reads it as on. What closing does then is in [closing-and-copies.md](closing-and-copies.md).
- "Never" and 5 seconds for what was copied are on the list only for somebody who has them.
- "Never" says what it means: a copied password stays until something else is copied or FerrisPass locks, and the vaults stay open while the Mac and its screen are awake.
- The time for the launch file is there only while an open vault has an entry that signs in to SAP GUI.
- An order for typing in is stored once it can be read and types the user or the password. Until then the one from before applies. The field says which of the two is missing. One that was stored earlier is typed if it can be read, so the row calls it broken only when Auto-Type cannot read it either or there is nothing in it to type.
- Nobody is asked to try the shortcut for typing in, or told that it worked, while the permission is missing or the order is broken.
- Whether FerrisPass has the permission for typing is looked up again when the window comes back to the front. The dialog of macOS appears only for the button on the page, and for ⇧⌘T in the main window on an entry that can be typed, without the permission.
- The row for the permission is there whenever it is missing, also while the shortcut is off: ⇧⌘T needs it too and sends people here. While the shortcut is off nothing is wrong, so the row is an offer and says what the permission is good for.

## Tests

No test reaches the keyboard, the login items, the network, the clipboard or the dialog for the password. Each of them has a stand-in that belongs to one test thread. `tests/settings_compat.rs` loads a new settings file with the settings of 0.9.2 and the other way round. A random test clicks through the sentence about locking from any settings and checks that the sentence and the lock agree.

## To check on a Mac

1. Record a shortcut with a German and a US layout: the names of the keys, ⌥L and ⇧⌥7.
2. Which keys never reach the field: ⌘Space, ⇧⌘4, ⌃↑, ⌘Tab, one of another app. ⌘Q and ⌘W do reach it and do nothing else.
3. Open at login: switch it on, find FerrisPass under Login Items, switch it off there and come back to the window, log out and in. No window, no Touch ID dialog, vaults locked, the shortcut and the first click in the Dock work.
4. Take the icon off the menu bar, quit and start again, and put it back.
5. Install the command from the menu, cancel once, install it, remove it. Put a file of your own at `/usr/local/bin/ferrispass-cli` and try again.
6. Switch FerrisPass off and on under Accessibility and come back to the window each time.
7. The rows for updates offline, from the disk image, and with a real update.
