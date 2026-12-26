# Text fields

GPUI Kit draws every text field and does the editing. What the edit keys mean at the edge of a field, and what a field of one line makes of several lines, is decided by FerrisPass, in `src/ui/ds/components/input_keys.rs`. The versions of the Kit do not agree about either, and a password is not the place to find out.

## What is pasted

| The field holds | A line break or a tab inside | At the start and the end |
|---|---|---|
| words: a name, a user name, a host, a search | one space | goes, with the spaces beside it |
| a link: the address of an entry, the link to a shared vault | nothing, if all of it is one link that was wrapped. Otherwise one space | goes, with the spaces beside it |
| a password, a PIN, a security code, a hidden field | nothing is taken | goes, and spaces stay |
| the key for one-time codes | one space. Pages show such a key in groups and over two lines, and whoever reads it leaves out every space | goes |
| an `otpauth://` link in the same field | nothing is taken | goes |

A mail or a terminal wraps a long link, and the parts belong together. It is one link if it begins with a scheme, the first line has the whole host, nothing in it is a second link, and no line is empty or has a space or a tab inside. With `https://example.com` and a name below it the host is not over yet, and `example.comnora` would be another website, so there is a space. A slash or a backslash in front of the host does not end it, because browsers skip both. Behind the host nobody can tell a name from the rest of a link: `https://example.com/login` and `nora` below it come together, as they always did. The field is readable, so whoever pasted it sees that. The form does not know whether a field of somebody's own holds a link, so there it is a space.

A field for a secret that takes nothing keeps what it had and says so in the line where it says what is wrong with it: "That is more than one line. Copy only the password." It is a hint and no error, VoiceOver reads it out, and it goes with the next letter, a lock and the page. In the entry form it also goes when the cursor leaves the field. Joining the lines would make another password, and in a masked field nobody would see it. The sentence says nothing about what was on the clipboard, and nothing of it is kept.

A hidden field of somebody's own says only "This field holds a single line". All of a list of recovery codes belongs in it, so "copy only what belongs in it" would be wrong. The notes could hold them, but anybody can read those as soon as the page of the entry is open. Hidden fields with several lines are not there yet.

An entry from another program can have a password with a line break or a tab in it. It stays as it is until somebody types another one over the dots. With the eye open it shows as a text and takes no letters, because an input of one line would lose the break with the next one. The other line ends of Unicode count as well, as they do in a paste.

What anybody can read is less strict. A field of somebody's own with a line break or a tab in it has several lines and keeps both. Title, user name and link have one line. A break or a tab in them shows as one space, by the table above, and stays in the vault until somebody types there. The Kit would leave it out, and "Maria" and "Vogt" would be one word with the next letter.

What macOS types itself, such as dictation, AutoFill and the emoji panel, does not come through here. The Kit drops line breaks from it.

## Copy, Cut, Undo and Redo

They end at the field that has the keyboard, also when they find nothing to do there or the field is only there to read. Otherwise ⌘Z in an empty name would go on to the window and bring a deleted entry back, and ⌘C there would copy the user name of the entry behind it.

Two search fields are meant to be different and stay so. In the search of the main window and of quick access, ⌘C with nothing selected copies the user name of the entry that is shown, and ⌘Z in the search of the main window takes back a deletion when nothing was typed since.

## A new field

Every input stands in an element with `keys_of_one_line` or, for notes, `edit_keys_end_here`. The test `every_input_has_its_keys` reads the source and names one that does not. `SecretInput` and the parts of `ds` have it already.
