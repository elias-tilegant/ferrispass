# Connecting a vault

How a vault that is open on this Mac gets a copy somewhere else or syncs with a file that is there already, how somebody signs in again for one that has a copy, and how another Mac gets to it. One window does all of it.

## The window

| Where | What |
|---|---|
| `src/ui/windows/connect/` | the window: the keys, the browser, and when it goes |
| `src/ui/vm/connect/` | what each page says, in both languages |
| `src/app/connect/` | which page comes next |
| `src/app/services/first_copy.rs`, `file_there.rs`, `join.rs`, `sign_in_again.rs` | what the pages ask for |

It looks like the window of the first start and is made of the same parts. The name of the vault stands at the end of its bar.

- There is one. Asked for again it comes to the front. It is about something else only if nothing on it would be lost: somebody who is signing in for one vault does not lose that because they press "Sign in" at another.
- It opens over the window in front, and whatever led to it stays open behind it.
- Closing it is "Cancel" where that stands on the page. ⌘W, Escape and the red button do the same. None of them locks anything.
- A lock closes it, except while somebody signs in again. That needs nothing of the vault.
- The last pages say where the copy is. They go when that is no longer so: the vault was disconnected or has another copy by now. A copy that was moved in iCloud Drive is still the same. For a vault that leaves the list the window closes too. A step that goes on, such as a sign-in, ends first.
- Some pages come by themselves, such as the one after the browser, and "Create the copy" then stands where "Copy the code" was. So nothing that is pressed in the first 0.3 seconds of such a page counts. A page is also a new one when its main button does something else.
- Return presses the button with the keycap. It waits these 0.3 seconds on every page, also on one that a press led to: whoever presses it twice has not read the second page. Where the choice is somebody's own, no button has the keycap. The digits and the arrows choose.
- The browser opens once for each press that says so, and only for an https address. The code is on the clipboard by then, and ⌘C copies it again. It is no secret: it is good for a few minutes, and only together with an account.
- While FerrisPass asks Microsoft whether an account is still signed in, the page before stays for 0.3 seconds. The one that says so would only flash up.

It opens from the row about the sync in the settings, from "Sign-in needed" at the foot of the sidebar, from the menu of a vault that is signed out, and with ⌘R while the sign-in is missing. If vaults of several accounts are signed out, the foot asks which one is meant. That list goes when there are other accounts to sign in with than when it was opened. A vault that is not in front has the sign as well.

## The steps

`src/app/connect/copy.rs` decides which page comes next, and `src/app/services/first_copy.rs` does what the pages ask for. Nothing is made before somebody presses "Create the copy", and the check comes after the first sync, not before it.

- **The account.** If the vaults on this Mac sync with one Microsoft account and its sign-in still works, nobody has to sign in. With two accounts nobody but the person knows which one is meant. Somebody who was invited to an organization has no OneDrive there, so that one does not count.
- **The name** is the one of the vault file, without what a disk, iCloud Drive, Windows or OneDrive refuses. If nothing is left of it, it is "FerrisPass". If the name is taken, the window turns to the [file that has it](#a-file-that-is-there-already). For a second copy that file stays as it is, and the copy gets the next number. In iCloud Drive FerrisPass can look for a free one. OneDrive says it name by name.
- **Cancelling.** A copy in iCloud Drive goes again, at every moment until the first sync has worked. The vault then has no sync, as before. A copy that another Mac has changed by then stays, and the vault goes on syncing with it. One that is on its way to OneDrive cannot be cancelled. Closing the window is the same as cancelling.
- **A lock** is not. It ends the pages and the sign-in, and what is being made goes on. The vault finds its copy when it is unlocked. If the lock came before the copy was begun, there is none. If nothing came of it, a notice says so, as it does if the window was closed.
- **Disconnecting** a vault whose copy is being made does not stop the copy. It stays, as after every disconnect, but the vault is not tied to it, and a notice says where it is.

## How far a copy is

`AppState` has one entry for each copy, with a number of its own. The code is in `src/app/state/connect/copy.rs`. The copy is being made, or the vault is tied to it and no sync has worked yet, or nobody wants it any more. "Cancel", a lock, a disconnect, the end of every step and the window all ask this entry, so they cannot say different things. It goes when the first sync has worked, when the vault is locked or disconnected, or when what is left of the copy is cleaned up.

- It belongs to the vault, not to a window or a dialog. Another connection does not end it. The end of an older copy closes no dialog of a newer one.
- As soon as the vault is tied, the first sync begins, whoever is watching. So what was saved while the copy was being made arrives.
- If the first sync finds a change of another Mac, the entry says so before the merge begins, and from then on nobody can cancel the copy. Afterwards both files have that change in them, and nobody could tell it from what the vault has sent.
- Whoever gives up a copy reserves its cleanup at the same moment. Everything that is connected after that waits for it in the background. So a second copy of the same vault begins when the first one is gone.
- Until its end the vault does not look for settings on disk. They can be those of a copy that goes again.

## A new copy in iCloud Drive

`service::publish_icloud_binding` puts the file into iCloud Drive and ties both together. It never replaces a file. If the last folder of the path is missing, it makes it. If something goes wrong after that, the copy goes again, and so does the folder if FerrisPass has made it and it is still empty. If the copy cannot be removed, the error says where it is.

`service::take_back_from_icloud` does the same for somebody who cancels. It deletes the copy only while it is byte for byte what this vault has sent. Otherwise another Mac has used it by then: it stays, the vault goes on syncing with it, and a notice says so. The folder goes with the copy if FerrisPass has made it for this very copy and nothing else is in it. The settings go first and come back if the copy cannot go. If they cannot come back either, or the vault has others by then, the notice says where the copy is.

## A new copy in OneDrive

`service::copy_to_onedrive` puts the file into the folder "FerrisPass" in the OneDrive of the account that has just signed in, and ties both together. It needs no permission that FerrisPass does not ask for already. The code is in `src/sync/graph/new_file.rs`.

It never replaces a file:

1. It looks whether the name is free.
2. It sends the file through an [upload session](https://learn.microsoft.com/en-us/graph/api/driveitem-createuploadsession) that has to fail if the name is taken, whatever the size of the vault. Microsoft documents what happens then: status 409 with `nameAlreadyExists`. For a simple upload it only documents how to ask for it.
3. An answer that is not documented counts as "nothing was made".

If the last part was sent and no answer comes, or an odd one, the file can be there all the same. Then FerrisPass ends the session, so that nothing can come of it any more, and compares what lies there with what it sent. Two vaults never have the same bytes, but two Macs can have the same vault, and both can send it. So a copy that is found this way can be the one of somebody else. The vault is tied to it, because it is the right one to sync with, but FerrisPass never deletes it. It deletes only what Microsoft has said is new.

| What the caller hears | What is so |
|---|---|
| the settings | The copy is there, and the vault is tied to it |
| `NameIsTaken` | The file with that name is as it was |
| `NoRoom` | OneDrive is full, and nothing was made |
| `FolderIsTaken` | "FerrisPass" is a file there, or a shortcut to a folder of somebody else. Nothing was made. Trying again helps once what is there has another name |
| `NameNotAllowed`, `NoContent` | OneDrive takes no such name, or the vault file is empty. Nothing was sent |
| `Nothing` | Nothing was made |
| `NobodyKnows` | The last part was sent, no answer came and nobody could look. The page has to say that the file may be in OneDrive. If it is, the next try finds the name taken |
| `Before` | The vault is as it was. It is connected already, Microsoft did not say who has signed in, or the settings or the sign-in could not be stored. In the last case the copy is in the recycle bin of OneDrive |
| `CopyStays` | The settings or the sign-in could not be stored, and the copy can still be there: it could not be deleted, the answer to that got lost, somebody has changed it, or somebody else can have made it. The vault is as it was, and the error has the address of the copy |
| `WithoutSignIn` | The copy is there and the vault is tied to it. The sign-in could not be stored, and the settings could not be deleted then. Disconnecting or signing in again helps |

The folder stays, also if there is no file in it afterwards. In a shortcut to a folder of somebody else the copy would not be where the page says, so nothing is made there.

The version of the copy comes with the answer to the upload. FerrisPass never asks for it later, because somebody can have changed the file by then, and the next save would overwrite that change. If it has to look for the copy, it asks for the version first and for the bytes after that. Without a version the first sync compares both files.

The address of an upload session works for whoever has it, without a sign-in. The address behind a download does too. So the errors of `sync::http` name no address. An answer that nobody understands is not repeated in an error either, and of a refusal only the status and the code are kept, because the storage behind such an address, or a proxy on the way, can put it into its text.

`new_file::is_name_allowed` knows the names that [OneDrive refuses](https://support.microsoft.com/office/64883a5d-228e-48f5-b3d2-eb39e07630fa). It also refuses control characters, a dot at the end and names like `NUL.kdbx`, which Windows cannot open. `#` and `%` are allowed: an [older page](https://learn.microsoft.com/graph/onedrive-addressing-driveitems) forbids them for work accounts, the current one does not. If an organization still does, nothing is made.

## A file that is there already

The vault can be in the cloud already, from another Mac or from an earlier try. Two ways lead to that file. A copy whose name is taken turns to the file that has the name. "It is there already…" on the page of a new copy in OneDrive leads to the files the account can open, or to a link. Those are the pages for joining a shared vault, and here they only choose: nothing is fetched to this Mac.

`src/app/connect/there.rs` decides which page comes next, `src/app/services/file_there.rs` does what the pages ask for, and `src/app/state/connect/there.rs` looks into the file and ties both.

1. **The look.** FerrisPass brings the file into memory. Only when it is there does it take what opens the vault here and try it: a server can take long, and a lock in that time would not reach a key that waits. Nothing is written for that, neither here nor there. The page says whether it is this vault, how many entries each side has and when it was saved. If the file belongs to another vault on this Mac, it is not opened.
2. **Its password.** If the file does not open, it is most often this vault with an older or newer password, so the page asks for that one. It is tried together with the key file of the vault here, and the page says so if that is what does not fit. A try takes as long as an unlock, so there is one at a time. "Cancel" ends the wait at once and leaves what was typed. The answer counts for nothing then.
3. **The tie.** Only the button that says "Sync" ties both. FerrisPass asks for the version of the file once more right before that. If somebody has saved it since the look, FerrisPass looks again, says so and waits for another press. The settings name no version of the other file and no time at which both were the same, because nobody has compared them yet. So a crash right after the tie loses nothing: the next unlock finds the settings and compares.
4. **The first sync** is an ordinary one, and no lock is held across a request. If somebody has to decide something, neither file is written, and the page says how many decisions are open and leads to "Differences" in the main window. Otherwise both are put together, first here and then there, and the file there is only replaced if it is still the version that was compared. The page says how many entries have come from there: those that are new here or not what they were, also where somebody has decided that. It leads to the steps for another Mac.

- Until something is written, "Cancel" and closing the window end the tie, and the vault has no sync, as before. Once somebody has decided everything, the vault has what comes from there, and that counts as written even if the save has to wait for another one. After that the sync goes on without the window. The file there is never deleted.
- What somebody types for the file is a master password. It is gone with its page, with a lock and with the window. The key that has opened the file stays with the open vault until both files have the key of the vault here. If FerrisPass is locked or quits before that, the sync asks about the other password, as it does when somebody has changed it on another Mac.
- A page that says "the master password from here then applies there too" says so before the press, because other Macs need it from then on. That depends on what opens the file at the last look, not on what somebody has typed once.
- What the owner has marked in the vault here is noted right before the tie. A mark that comes out of a file others get to is not the owner's.
- If the vault gets a sync from somewhere else meanwhile, no page offers one any more. The page for a vault that syncs comes instead. A page for a vault that has left the list closes, except while both are put together.
- If the account may only read the file, what came from there stays, and the page says that the changes from here are missing there.

"It is another vault" means that FerrisPass finds nothing both have in common. It ties nothing then, whatever opens the file.

## To check on a Mac

Nothing here was tried with a real account. With a work account:

1. Make a copy: it is in the folder "FerrisPass", another Mac can open it, and a change made there arrives here.
2. Disconnect the vault and make a copy with the same name again: FerrisPass says that the name is taken, and the file in OneDrive keeps its version.
3. Make a copy of a vault that is larger than 10 MB, for example one with files in it.

With iCloud Drive:

4. Make a copy: it is in the folder "FerrisPass" there, and a second Mac opens it.
5. Disconnect the vault, delete the copy, make another one and cancel at once: the folder is empty afterwards, on the other Mac too, and the vault has no sync. Delete the folder as well and do the same: it is gone again afterwards.

With a file that is there already:

6. Copy a vault to a second Mac, change an entry on each and disconnect the first one. Make a copy in iCloud Drive there: the name is taken, the page says that it is this vault, and after the sync both Macs have both changes.
7. The same with a file in OneDrive, once from the list and once with a link. Change one entry on both Macs before: the page says that one decision is open and leads to it.
8. The same with another master password on the second Mac: the page asks for it. Another program that listens for keys hears nothing meanwhile. Minimize the window with ⌘M and with the yellow button while a password stands there: the picture in the Dock does not show it, and the field is empty afterwards.
9. Cancel while a password is checked, and close the window while both are compared: nothing is written, and the vault has no sync.

In the window:

10. Switch iCloud Drive off and choose it: "Open System Settings" goes to the page of the Apple Account, and the steps on the page have the names of the switches there. Switch it on and come back: the page goes on by itself.
11. Copy the link of a vault in your own OneDrive and use it on another Mac with the same account.
12. With VoiceOver: each page says its heading and what changed, and the code is read letter by letter. The field for the password of a file has its name, and what is wrong with it is said at once.
