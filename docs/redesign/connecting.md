# Connecting a vault

How a vault that is open on this Mac gets a copy somewhere else. The window for it comes later. This page describes what lies under it.

## A new copy in OneDrive

`service::copy_to_onedrive` puts the file into the folder "FerrisPass" in the OneDrive of the account that has just signed in, and ties both together. It needs no permission that FerrisPass does not ask for already. The code is in `src/sync/graph/new_file.rs`.

It never replaces a file:

1. It looks whether the name is free.
2. It sends the file through an [upload session](https://learn.microsoft.com/en-us/graph/api/driveitem-createuploadsession) that has to fail if the name is taken, whatever the size of the vault. Microsoft documents what happens then: status 409 with `nameAlreadyExists`. For a simple upload it only documents how to ask for it.
3. An answer that is not documented counts as "nothing was made".

If the last part was sent and no answer comes, or an odd one, the file can be there all the same. Then FerrisPass ends the session, so that nothing can come of it any more, and compares what lies there with what it sent. An encrypted vault has the bytes of no other one, so the same bytes are its own copy.

| What the caller hears | What is so |
|---|---|
| the settings | The copy is there, and the vault is tied to it |
| `NameIsTaken` | The file with that name is as it was |
| `NoRoom` | OneDrive is full, and nothing was made |
| `Nothing` | Nothing was made |
| `NobodyKnows` | The last part was sent, no answer came and nobody could look. The page has to say that the file may be in OneDrive. If it is, the next try finds the name taken |
| `Before` | The vault is as it was. It is connected already, Microsoft did not say who has signed in, or the settings or the sign-in could not be stored. In the last case the copy is in the recycle bin of OneDrive |
| `CopyStays` | The settings or the sign-in could not be stored, and the copy could not be deleted then or somebody has changed it. The vault is as it was, and the error has the address of the copy |
| `WithoutSignIn` | The copy is there and the vault is tied to it. The sign-in could not be stored, and the settings could not be deleted then. Disconnecting or signing in again helps |

The folder stays, also if there is no file in it afterwards. If "FerrisPass" is a file there, or a shortcut to a folder of somebody else, nothing is made: the copy would not be where the page says.

The version of the copy comes with the answer to the upload. FerrisPass never asks for it later, because somebody can have changed the file by then, and the next save would overwrite that change. Without a version the first sync compares both files.

The address of an upload session works for whoever has it, without a sign-in. The address behind a download does too. So the errors of `sync::http` name no address.

## To check on a Mac

Nothing here was tried with a real account. With a work account:

1. Make a copy: it is in the folder "FerrisPass", another Mac can open it, and a change made there arrives here.
2. Disconnect the vault and make a copy with the same name again: FerrisPass says that the name is taken, and the file in OneDrive keeps its version.
3. Make a copy of a vault that is larger than 10 MB, for example one with files in it.
