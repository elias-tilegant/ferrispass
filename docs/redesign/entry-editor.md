# The entry editor in the new window

An entry is edited where it is read: the form stands in the place of the page, in the same column, with the list beside it. It is the first editor of FerrisPass that knows every kind of entry, says how many changes there are and takes each of them back.

It comes with the new main window, so it is in debug builds only, see [p2-07d-main-window.md](p2-07d-main-window.md). The old window keeps its dialog until it goes. From the new one the dialog cannot be reached any more.

## Who does what

| Where | Has |
|---|---|
| `src/app/editor/`, `src/app/state/editor.rs` | What is in the form, what is a change, what may be saved, and every sentence about it |
| `src/ui/ds/components/main_window/edit*.rs`, `editor.rs` | The parts, each in every state in the gallery |
| `src/ui/windows/main/edit/` | The inputs, the lists, the focus and the ways out |

The window decides nothing a second time. A word that stands in the form and in the reading view is the model's.

| File in `src/ui/windows/main/edit/` | Has |
|---|---|
| `mod.rs` | `Editor`, how it opens, and how the form is laid out |
| `boxes.rs` | One input for each field, what goes from it into the form, and the eye |
| `draw.rs`, `fields.rs` | The page: the bar, the kind and the place, the lines with their marks |
| `lists.rs` | Everything that opens: kinds, places, the rule for a password, choices, the menu of a field |
| `save.rs` | Save, its answers, and what the page does after it |
| `leave.rs` | The ways out |
| `answer.rs` | The one way in for the verbs of the bar and for a value from elsewhere |
| `dates.rs` | A date as the language writes it |

## What it promises

- **Nothing typed is gone without an answer.** Another entry, an arrow in the list, a place, a new entry, the lock, another vault, closing the window, Quit and the restart for an update all ask "Save first?" when something would be lost, and go where the person wanted to once it is answered. What lies over the form closes for the question. The lock that comes by itself asks nobody, as before.
- **After a save the vault looks after the change.** While the file is written, and after a save that failed, nobody has to stay in the form: the change is in the open vault. A lock keeps it behind the lock until it is in the file, Quit, closing the window and the restart for an update wait and say so once, and another vault leaves it where it is (`tests/after.rs` has one test for each). The form closes when the save is through, unless somebody goes on editing.
- **What a sync has put over a save is a change again.** While a save is not in the file yet, a sync can bring another value for the same field, or an entry can be deleted for good. The form then says that this is no longer saved and keeps what was typed. Leaving asks about it, and the next save asks which of the two counts. Whoever types back what was there before is told nothing any more.
- **An answer is one that was given to the question.** Every verb of the bar, and those beside a value from elsewhere, go through one place (`answer.rs`). It takes a press only when what it answers had been on the screen for 300 ms before, and never the second half of a double click. So a double click on "Cancel" asks and does not discard, and a press that was on its way when a save failed does nothing. The page that comes up where the bar was waits just as long.
- **What moved was not pressed.** When a line goes, comes back, or a sync puts another folder into the open list, the next 300 ms take no press there. The mark in the list of folders stays on its folder. A list that opens under the pointer takes no second half of a double click, and a press beside an open list closes it and does nothing else.
- **Whoever goes on editing does not leave.** Any change of the form takes the question on leaving back, and so does opening a list. "Move to Trash" in the menu bar never means "Discard": only Command-Backspace does, while the bar asks and nobody is typing.
- **A key that is held only moves.** It goes on through a list, through the fields and through a text. It picks, closes, rolls, saves and answers nothing.
- **What an input shows is not what is saved.** Only typing goes from an input into the form. A value somebody only looked at stays as it is, down to its last blank and to the breaks an input of one line cannot show (`tests/untouched.rs`).
- **A secret is in an input only while somebody is in that field.** Before that the field shows dots that say nothing about its length. Typing over them replaces the secret, and Command-Z brings it back. Copy and Cut do nothing there, also while its eye is open. While the eye of a secret of several lines is open, such as that of a key, it is a text and no input, and letters do nothing to it. Under the dots it is replaced like any other. An open eye belongs to its field: it closes with "Hide", when the field goes, and when a sync puts another one there. Under the open list of the rule stands the password it has just made, and never the one that was there.
- **Whatever two keys make is a letter like any other.** An accent on a German keyboard waits for the next key. Over a hidden password it replaces it, under a dot from the first key on, and one that waits in vain counts when the cursor leaves, with Command-S and for the question on leaving.
- **The form does not move under the hands.** Its lines are laid out anew when the cursor leaves a field or after a press, never while somebody types.
- **The keyboard is always somewhere.** Whoever removes a field, takes a change back or closes a list is on what stands there now. The arrow, the eye and the cross of a field keep it, although a secret is drawn in another way once its eye opens or the cursor leaves it. Only what lies over the window keeps the keyboard from the form, also when a save ends meanwhile.
- **Everything shows in the smallest window.** The bar goes on in a second line before a verb is cut, and a list that is higher than the entry scrolls inside. The page does not scroll under an open list (`tests/room.rs`).
- **Every key the drawings name works.** Return goes to the next field and never saves. Command-S saves, also from the question. A Save that cannot be goes to the field that is missing or wrong.

A random test does anything of this in any order and compares the vault, the file and the inputs after each step (`tests/random.rs`).

## Wi-Fi and cards

Both are kinds of their own, in the list, on the page and in the form. The words for the kinds follow what is in the vault: with an SAP system, a server or a named remote access in it the ones for work come first, otherwise login, note, Wi-Fi and card. "VPN" in the title of a login is no sign of work.

- The number of a card shows in the form, because people compare it with the card in their hand. It is a protected value all the same: it leaves its input with the cursor, no copy gets out of the field, and it is covered like every secret while another app is in front or something lies over the window. So is a key for one-time codes that is not right yet. On the page it is under dots like the PIN and the security code.
- A card is valid until a month. "1129" becomes "11/29" when the cursor leaves the field, and a month that is none is said then.
- The copy keys go to what the entry has in that place: Command-C copies the number of a card and the name of a network, Shift-Command-C the PIN and Option-Command-C the security code.
- A network gets a password made of words, which a guest can type on a television.

An entry that has expired and gets a new password goes on counting as expired. A line under the password says so and offers "New date" and "No expiry".

## After a new password

The page says that the password still has to be changed on the website or in the system, and copies the one before for it. It stays until "Done" or the lock. For an SAP system Return in the list does not sign in while it stands, because SAP GUI would send a password the system does not know yet; the button still does.

The copy of the previous password goes through the clipboard service like every other. The head of the list says that it is the previous one, and the line of the password does not claim to have been copied.

## What it does not do yet

- Attachments are added with the file dialog, not by dropping them on the form.
- "Take from a message" and "Connect first" are drawn and not built.

## To try on a Mac

- The file dialog for an attachment, with one file, with several, and closed without one.
- An accent, an umlaut and the accent key twice over a hidden password, with a German keyboard.
- VoiceOver through a form with a wrong value, a question and a failed save.
- Quit from the menu bar, Command-Q, Command-W and a restart for an update with an unsaved entry.
- Closing the lid with an unsaved entry: the vault locks and asks nothing.
