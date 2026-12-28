# The display after typing

With its shortcut FerrisPass types a user name and a password into the app in front. If that did not work, only the main window said so, and that is behind the other app. Now a small display floats at the lower edge of the screen and says what happened.

It also says what is left to do in another app. There is one such case: SAP GUI was started without a password it cannot be handed, and that is on the clipboard for its logon screen ([p1a-10-quick-access.md](p1a-10-quick-access.md)).

The window is in `src/ui/windows/hud.rs`, what it says in `src/ui/vm/hud.rs` and `locales/hud.yml`, how it is drawn in `src/ui/ds/components/hud.rs`, and the calls to AppKit in `src/platform/floating.rs`. The design gallery has a page with everything it can say.

## What it promises

- **It never takes the keyboard.** It is a panel that does not activate its app, and AppKit is told to give it the keyboard only if something in it needs typing. Nothing does. It has no shortcuts, and Escape stays with the app in front. If AppKit does not know the window as such a panel, it is closed before anybody sees it.
- **There is one at a time.** Each typing gets a number. The next one takes the display away, and what an older one still has to say is dropped. The timer of an older one does nothing. AppKit goes on listing a window for a while after it was closed, so a display gives up its title as it goes and cannot come back in the place of the next.
- **A success goes after 1.5 seconds.** Everything else stays until a click, the next typing or a lock, or until somebody does what it asks for: quick access opens, by whatever way, or a window of FerrisPass comes to the front. A lock takes it away before it returns.
- **What is left to do stays while it can be done.** "Password copied" is there for as long as a launch file would be kept, and goes with the copy, with the next copy or sign-in, with "OK", with the next typing, when quick access opens, or at a lock. A window of FerrisPass that comes to the front does not take it away, because one often is in front until SAP GUI has started.
- **It says nothing out of a vault.** Somebody may be sharing the screen. Its words are picked from a list, and the only text from outside that fits in is the name of the app that came to the front, on one line and cut after 32 characters. No entry, no user name and no title of a window.
- **Every way typing can end has its words.** The list is a `match` without a catch-all, so a new one does not compile without a sentence. Only a run that was called off ends silently, as before.
- **A click means what was on the screen.** The press has to begin 300 ms after the words came up. An earlier one was meant for the app below.
- **A countdown can be called off.** ⇧⌘T by mistake types a password into whatever is in front three seconds later, so the countdown has "Cancel". After it nothing is typed and nothing is said. A click that comes once the typing has begun does nothing, because half a password in a field is worse than all of it. The next typing, by either shortcut, takes the place of a countdown as well, so no second password follows it. A press of ⇧⌘T that types nothing, because no entry is selected or a dialog lies over it, ends the countdown before it too. So the menu bar offers the command without an entry as long as a countdown runs, and otherwise only with one.
- **One login is typed at a time.** While FerrisPass types, another press of either shortcut does nothing. Two runs would type into each other, and the password could stand in the field for the user name. What became of the first one is said at its end.
- **A button is there only if it helps.** "Open Quick Access" opens the panel, and leaves it open if it is open. If the permission is missing or the order is not understood, the button leads to the settings. If a window has to come to the front first, there is only "OK".
- **The main window speaks for itself.** While it is in front, it says why nothing was typed, where all its answers stand, and there is no display. That something was typed needs no word there. After ⇧⌘T it says first how long is left, and those words go when the countdown ends. If there is nothing to type, because the entry is a note, is not to be typed, or the order is not understood, it says that at once and there is no countdown. As soon as another app is in front, the display goes on counting. It counts beside the other windows of FerrisPass as well, because they say nothing about it.

It works without a main window as well. That is so only during the first start, and then it says that FerrisPass is not set up yet.

## How it looks

The surface is the one for things that float, a check in green or the sign for attention in ocher, what happened in bold and below it what helps. The buttons are quiet, because there is nothing FerrisPass wants from anybody. The window is opaque and as large as its words, so macOS draws the corners, the hairline and the shadow, as it does for quick access. macOS also lets it fade in and out. Nothing moves, so Reduce Motion changes nothing.

The words wrap at 420 points. With the buttons beside them the longest sentence is a little narrower than the quick access panel.

## VoiceOver

The display is an alert after a failure and a status otherwise, named by all it says. On a Mac neither is read out by itself, so the words are a live text as well, as in the bar of quick access. AccessKit makes an announcement of AppKit out of that. A countdown is told once, as it begins.

AppKit can also be asked for an announcement directly. That call is `unsafe` in objc2, so it is not used. Nobody knows yet whether VoiceOver hears a window that never has the keyboard; see below.

## To check on a Mac

1. Press the shortcut in an app no entry fits. The display comes up in the lower middle, above the Dock, and typing in the app goes on without a click. Escape closes something in the app and not the display.
2. Click "OK", and "Open Quick Access". The app in front stays the active one in both cases, and after "OK" its caret still blinks.
3. Click into the display beside the buttons, then type: the letters go to the app.
4. Do the same over an app in full screen, on another Space, and with the Dock at the side and hidden.
5. With two displays: it comes up on the one with the window that has the keyboard, also if that is not the one with the menu bar.
6. Hide FerrisPass with ⌘H and press the shortcut: the display comes up, and the main window stays hidden.
7. ⇧⌘T in the main window, then switch to another app: the display counts down there. Switch back: it goes.
8. The same, and click "Cancel" in the display: it goes, nothing is typed, the other app stays in front with its caret, and the next ⇧⌘T types.
9. Lock with the menu bar item while a failure is on the screen: it is gone.
10. Beside the quick access panel, light and dark: same corners, hairline and shadow, also on the display with one line.
11. With VoiceOver on: a failure is read out without a click, a success and a countdown too, the countdown once. The buttons can be reached and pressed.
12. Set the text size of FerrisPass to large: nothing is cut off, in both languages.
13. It fades in and out in its place and does not move, also with "Reduce Motion" on, and at no time it is seen in another size.
14. Turn off the permission under "Accessibility" and press the shortcut: the button leads to the settings, and they come to the front.
15. The menu "Window" has no item for the display, neither while it is there nor afterwards.
16. Press the shortcut twice in a row where no entry fits: there is one display, and its buttons work. Then open quick access with its own shortcut: the display goes.
17. Press the shortcut twice quickly over a form an entry fits: user name and password stand in their fields once, and the display says so once.
18. While a failure is on the screen, click the icon of FerrisPass in the Dock, and another time come back to its settings: the display goes at once.
