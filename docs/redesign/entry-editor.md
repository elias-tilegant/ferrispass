# The entry editor

An entry is edited where it is read: the form stands in the place of the page, in the same column, with the list beside it. It is the first editor of FerrisPass that knows every kind of entry, says how many changes there are and takes each of them back.

It is a part of the [main window](p2-07d-main-window.md).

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

## The ways into it

| From | Begins |
|---|---|
| Command-N, "New Entry" in the menu bar, "+" over the list, "New entry" on an empty page, quick access | A new entry in the folder that is shown, at its name. What was searched for is the name already |
| "New entry" in the menu of a folder | A new entry in that folder |
| Option-Command-G in quick access | The same with a password in it |
| Command-E, "Edit" on the page, in both menus and in the menu bar | At the name |
| "Move to folder..." in both menus and in the menu bar | With the list of the folders open. In a form that is open the list opens |
| "Duplicate" in both menus and in the menu bar | A new entry with everything of the one that is shown, in the same folder. Its title is selected |
| "Change password" on "Security", with its key or a click | In the password |
| "Enter the new details" there, for an entry with nothing but a date to change | In the date |
| The verb beside the notice that an entry expires, on its page | In the password |
| "Add it" and "Correct it" on the page of a system | In the field the page has just named |

An entry with more than 1,000 tags, extra fields or files, with more than 1 MB of text or with files of more than 1 GB can only be read, and there is no copy of it either: the form goes over all of it with every key. The head of the list says so on each of these ways, in as many lines as that takes.

Shift-Command-N while the list of the folders is open asks for the name of a new one there. `ferrispass-cli` changes the file by itself and opens no window.

## What it promises

- **Nothing typed is gone without an answer.** Another entry, an arrow in the list, a place, a new entry, the page "What's new", another vault, Quit and the restart for an update all ask "Save first?" when something would be lost, and go where the person wanted to once it is answered. A date nobody can read, a value in an extra field that has no name yet and an extra field with a name that is there already count as well, although no save can take them, and keep the form open when a save is through. The bar counts such a field with the changes. A name of blanks is none, and the same value without a name in the file is another one. What lies over the form closes for the question, and no key answers one that something covers. Whatever window it was wanted in, the main window comes to the front to ask. The first start waits for the answer before it brings another vault, and so does a shared vault that arrives meanwhile. A new vault that is ready stays behind the form, and a notice says where it is. Only the vault of the form waits for it: another one can be removed, or ask about its file, as if there were no form. A lock asks nothing, whoever or whatever locks, because nothing is lost with it: the form is there again after the unlock. See [entry-behind-a-lock.md](entry-behind-a-lock.md).
- **A copy is in the vault once somebody saves it.** Until then "Duplicate" has made nothing, and "Cancel" on a form nobody has touched asks nothing and shows the entry it came from. The form holds the copy as the entry was when somebody pressed "Duplicate". So it does not matter what becomes of that entry meanwhile, whether a sync changes it or it is deleted for good, and what the form does not show is saved as it was then too: which fields are protected, Auto-Type, the colors, the override URL, an icon of its own and what other programs have stored. Its earlier versions stay behind, and so does what FerrisPass has noted on it about answers after a sync. One function in the vault makes the copy (`src/keepass/document/editing/copy.rs`), and a save writes the form over it in one step or changes nothing. The copy is a new entry with its own dates. If its folder is gone, the form says so and waits for another one (`tests/copies.rs`).
- **After a save the vault looks after the change.** While the file is written, and after a save that failed, nobody has to stay in the form: the change is in the open vault. A lock keeps it behind the lock until it is in the file, Quit, closing the window where that locks and the restart for an update wait and say so once, and another vault leaves it where it is (`tests/after.rs` has one test for each). The form closes when the save is through, unless somebody goes on editing. When somebody has left and a sync brings a later version before the file has theirs, theirs stays in the vault as an earlier version.
- **Nothing on its way is called taken back.** While the file is written the verb is "Close" and not "Cancel", for VoiceOver as well. Nothing moves when it changes, and a press that began on "Cancel" does nothing. The question on leaving goes once it is answered, and they get where they wanted to once the file has the change. Whoever types on during a save and leaves is asked "Save the new changes too?". "Discard" then takes away only what was typed since the save began, with everything the form said about it. If that save fails, the form is there with what was saved last and says why, and nobody goes anywhere (`tests/during.rs`).
- **The question on leaving is about the form.** "Discard" in it never takes anything out of the vault. After a save that failed it is "Save the new changes too?" as well, and what was saved waits for its next try, also behind a lock. Only the bar that says "not saved" gives all of it up, with a "Discard" of its own. When a try that FerrisPass makes by itself fails for the same reason again, the question stays, and so do the reason, the fields under it and the cursor (`tests/failed.rs`).
- **What a sync has put over a save is a change again.** While a save is not in the file yet, a sync can bring another value for the same field, or an entry can be deleted for good. The form then says that this is no longer saved and keeps what was typed. Leaving asks about it, also when only a part of a save that failed was put over, and the next save asks which of the two counts. Whoever types back what was there before is told nothing any more.
- **Giving up leaves what the syncs have made of the entry.** While an edit waits for the file, a merge runs twice: for the vault as it is, and for the vault without the edits. What the second one makes of the entry is what "Discard" brings back, with its earlier versions (`src/keepass/document/editing/answered.rs`). [What that leaves open](#where-giving-up-has-limits) is below.
- **An answer is one that was given to the question.** Every verb of the bar, and those beside a value from elsewhere, go through one place (`answer.rs`). It takes a press only when what it answers had been on the screen for 300 ms before, and never the second half of a double click. So a double click on "Cancel" asks and does not discard, and a press that was on its way when a save failed, failed again or was replaced does nothing. The eye of the value from elsewhere is no answer: a second click on it hides the value, however quick it is. The page that comes up where the bar was waits just as long.
- **What moved was not pressed.** When a line goes or comes back, a file comes in, or a sync puts another folder into the open list, a press that began in the 300 ms after that does nothing there. The mark in the list of folders stays on its folder. A list that opens under the pointer takes no second half of a double click, and a press beside an open list closes it and does nothing else.
- **Whoever goes on editing does not leave.** Any change of the form takes the question on leaving back, and so does opening a list. "Move to Trash" in the menu bar never means "Discard": only Command-Backspace does, while the bar asks and nobody is typing.
- **A key that is held only moves.** It goes on through a list, through the fields and through a text. It picks, closes, rolls, saves and answers nothing, and the field that has the keyboard after a list closes gets no blank and no new line from it.
- **What an input shows is not what is saved.** Only typing goes from an input into the form. A value somebody only looked at stays as it is, down to its last blank and to the breaks an input of one line cannot show (`tests/untouched.rs`).
- **A secret is in an input only while somebody is in that field.** Before that the field shows dots that say nothing about its length. Typing over them replaces the secret, and Command-Z brings it back, unless a newer one has come into the field meanwhile. The key for one-time codes can be read while it is typed, and is under dots like the others once the cursor has left it, also when it is not right yet. Copy and Cut do nothing there, also while its eye is open. A password, the numbers of a card and a protected field of one's own are copied with the button beside the eye, and the password or the PIN of a card with ⇧⌘C as well, see below. While the eye of a secret of several lines is open, such as that of a key, it is a text and no input, and letters do nothing to it. Under the dots it is replaced like any other. An open eye belongs to its field: it closes with "Hide", when the field goes, and when a sync puts another one there. The open list of the rule shows the password it has just made, and never the one that was there: until it closes, somebody presses the eye, another app comes to the front or a minute is over.
- **Whatever two keys make is a letter like any other.** An accent on a German keyboard waits for the next key. Over a hidden password it replaces it, under a dot from the first key on, and one that waits in vain counts when the cursor leaves, with Command-S, for a copy, for the question on leaving and when a button changes the form.
- **The form does not move under the hands.** Its lines are laid out anew when the cursor leaves a field or after a press, never while somebody types.
- **The keyboard is always somewhere.** Whoever removes a field, takes a change back or closes a list is on what stands there now. Whoever was asked on the way out is in the list of the place they get to, unless something there takes the keyboard. The arrow, the eye and the cross of a field keep it, although a secret is drawn in another way once its eye opens or the cursor leaves it. Only what lies over the window keeps the keyboard from the form, also when a save ends meanwhile.
- **Everything has a name.** Other programs write fields, files and folders without one, or with nothing in it that shows. In the form they go by the words the page has for them, and VoiceOver reads those (`tests/blank_names.rs`). A name typed here has to be one that can be read: a title or a field name of nothing but unseen characters counts as none, also before the field has a value. What the file already has like that stays as it is and stops no save.
- **Everything shows in the smallest window.** The bar goes on in a second line before a verb is cut, and a list that is higher than the entry scrolls inside. The page does not scroll under an open list (`tests/room.rs`). The list of the folders is as wide as its widest row, up to a limit. Where that is not enough the keys of a row go, and its words are cut last. A bar without room to count the changes tells VoiceOver with the value of "Save".
- **The picture is the one of the list.** While somebody types it changes to the one the list has after the save: a key without a website, the letter of a new title, the sign of another kind. The icon of a website is stored with the entry and stays with another address. A new entry has the sign of its kind.
- **Every key the drawings name works.** Return goes to the next field and never saves. Command-S saves, also from the question. A Save that cannot be goes to the field that is missing or wrong.

A random test does anything of this in any order and compares the vault, the file and the inputs after each step (`tests/random.rs`).

## Wi-Fi and cards

Both are kinds of their own, in the list, on the page and in the form. The words for the kinds follow what is in the vault: with an SAP system, a server or a named remote access in it the ones for work come first, otherwise login, note, Wi-Fi and card. "VPN" in the title of a login is no sign of work.

- The number of a card shows in the form, because people compare it with the card in their hand. It is a protected value all the same: it leaves its input with the cursor, only its button copies it, and it is covered like every secret while another app is in front or something lies over the window. On the page it is under dots like the PIN and the security code.
- A card is valid until a month. "1129" becomes "11/29" when the cursor leaves the field, and a month that is none is said then.
- The copy keys go to what the entry has in that place: Command-C copies the number of a card and the name of a network, Shift-Command-C the PIN and Option-Command-C the security code.
- A network gets a password made of words, which a guest can type on a television.

An entry that has expired and gets a new password goes on counting as expired. A line under the password says so and offers "New date" and "Remove date".

## After a new password

There is one order in which nobody is locked out: copy the new password, change it on the website or in the system, and save it here last. Until then the vault has the one that counts there, and after that the old one is under "Earlier versions". The form says so under a password it has made, also in a vault that keeps no earlier versions, and the page "Security" has the same order in three steps.

So the form gives a secret away before it is saved. A button beside the eye copies what is in the field at that moment, hidden or not, with ⇧⌘C for the password and, on a card, for its PIN, as on its page. The password, the numbers of a card and one's own hidden fields have it. The key for one-time codes does not: the page does not give it away either. The copy goes through the clipboard service like every other and counts as no use of the entry. A check stands in the place of the glyph until the clipboard or the field has something else.

The form leads there too. If the address in it opens as a website, "Open website" stands under the hint and opens that address, which the vault may not have yet. It is there in a vault without earlier versions as well, where the old password is gone after saving. The form stays as it is. An SAP system has no such button: Quick Access signs in there with the password that is saved.

Whoever has copied the new password may have it on the website already, and "Discard" would leave it nowhere. So the question on leaving says below "Save first?" that the new password was copied and has to be saved here if it is already in use. After a save that failed "Discard" goes back to the file and takes the new password out of the open vault as well, so the bar says "do not discard it" for one that was copied. It does not say to save it, because for some reasons no further save can work. The sentence stays while FerrisPass tries again, or the fields below it would jump.

What counts is whether the file has the copied password, and not whether the clipboard still does. Whoever leaves and is asked about what they typed since the last save loses only that, so there the password that was saved last does not count either. For all this the form keeps a number that tells whether the password is the same, and not the password a second time. The key to that number is random, belongs to one form and is wiped with it. So nobody can try passwords against what the window still knows of a copy after a lock, and a form that is opened again shows no check mark for an older copy. It does not warn about one either: whoever closes the form after a failed save and opens it again is no longer told that the password was copied.

Once it is saved, nobody here can know whether it was changed there too. So the page asks, and copies the one before for it. It stays until "Done" or the lock. For an SAP system Return in the list does not sign in while it stands, because SAP GUI would send a password the system may not know yet; the button still does.

On the page "Security" the notice "New password saved" waits until that is done, because it would say the same twice. Its button to the next entry is there at once, and says only "Continue" where the name of that entry has no room.

The copy of the previous password goes through the clipboard service like every other. The head of the list says that it is the previous one, and the line of the password does not claim to have been copied. While the form is open the head of the list speaks of every copy, because the line it was made from is not there.

## Where giving up has limits

- The merge without the edit can have a question the other one does not have. Nobody is asked about an entry as it would be without their edit, and an answer about the edit does not count for it: the other side stands there, and ours is an earlier version. In a vault that keeps no earlier versions ours is gone then. It counts only if the edit is given up.
- The merge can fail without the edit and work with it. That needs an entry in the Trash that was changed elsewhere in the same second, or one without a time. The merge comes in all the same, and what the entry is without the edit is worked out from it. If the other side has won against the edit, it stands after "Discard" as well. If not, the entry is as the file had it, and the change from elsewhere is an earlier version, even if it is the later of the two. One such entry does this to every entry with an edit that waits. If it was deleted for good elsewhere, only the next sync says so, and if both sides had set the same password, "Discard" brings back the one before until then. In the random test that is about one merge in 80, because it puts entries without a time into many of its vaults.
- An entry that was deleted for good elsewhere stays while the edit waits. "Discard" puts it into the Trash as it was before the edit, with its earlier versions.
- Two syncs can come while one edit waits. If the first one deletes the entry for good without the edit, and the second one still has an older copy, "Discard" leaves that copy in its folder. If somebody had to decide in the first one, and the entry was deleted for good after the edit and before that answer, the second one takes it away with the edit, and "Discard" does not bring it back.
- If the edit moves an entry, and the folder it came from is deleted for good before a sync, "Discard" leaves the entry in the folder of the edit.
- If the copy in the cloud is merged and the result can't be written here, the vault does not take it while an edit waits. The next sync brings it again, whether the edit was saved or given up. If somebody had to decide something, the vault has the answer already, but a picture that came with it is only drawn after the next merge or unlock.

## What it does not do yet

- Attachments are added with the file dialog, not by dropping them on the form.
- "Take from a message" and "Connect first" are drawn and not built.

## To try on a Mac

- "Duplicate" from the menu of a row, from "…" and from the menu bar: the title is selected, typing replaces it, and "Cancel" leaves one entry.
- The file dialog for an attachment, with one file, with several, and closed without one.
- An accent, an umlaut and the accent key twice over a hidden password, with a German keyboard.
- VoiceOver through a form with a wrong value, a question and a failed save.
- Quit from the menu bar, Command-Q and a restart for an update with an unsaved entry.
