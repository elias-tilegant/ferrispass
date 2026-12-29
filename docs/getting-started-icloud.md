# A vault in iCloud Drive

A vault is one encrypted file with all your passwords in it. With iCloud Drive you have the same vault on all your Macs.

FerrisPass puts an encrypted copy of the file in iCloud Drive and syncs it with the file on your Mac. Only the master password of the vault opens them. Apple cannot read what is in it. Without a network, you keep working with the file on your Mac.

Your Macs need Apple silicon and macOS 26 or later, the same Apple Account, and iCloud Drive turned on. To share a vault with other people, use [SharePoint or OneDrive](./getting-started-sharepoint.md).

## On the Mac with the vault

If you have no vault yet, FerrisPass helps you make one when you open it for the first time. If you choose "In iCloud Drive" as its place, it is there already, and you can continue on the other Mac.

**1. Open the settings with ⌘, and choose your vault under "Vaults".** Next to "Sync" press "Set up…".

<img src="./img/getting-started/vault.png" width="600" alt="The page of a vault in the settings with the button Set up in the row Sync">

**2. Choose "iCloud Drive".** If it is turned off on this Mac, the next page shows how to turn it on.

**3. Press "Create the copy".** Before that, the page says where it will be: in the folder "FerrisPass" in iCloud Drive. "Another folder…" lets you choose another one. Your file stays where it is.

<img src="./img/getting-started/icloud-plan.png" width="345" alt="The page A copy in iCloud Drive, which says what stays here and what will be there">

That is all on this Mac. macOS uploads the copy as soon as it is online.

<img src="./img/getting-started/icloud-done.png" width="345" alt="The page It is in iCloud Drive with the steps for the other Mac">

## On the other Mac

**1. Open FerrisPass and choose "Open an existing one".** If FerrisPass already has a vault on that Mac, press ⌘O and choose "Open vault file…" there.

**2. Choose the file in iCloud Drive.** It is in the folder "FerrisPass", and its name ends in `.kdbx`. FerrisPass makes a copy of it on this Mac.

<img src="./img/getting-started/open-file.png" width="345" alt="The page Your vault file with a place to drag the file to">

**3. Type the same master password** as on the first Mac. If the vault needs a key file as well, copy that file to the other Mac yourself, for example with AirDrop, and choose it with "Choose key file…". Do not keep it in iCloud Drive next to the vault.

## From then on

- What you save is copied to iCloud Drive right away, and macOS brings it to the other Macs.
- FerrisPass checks for changes from the other Macs when you unlock the vault and then every 15 minutes, or as often as you choose in the settings of the vault. "Sync now" (⌘R) does it at once.
- If you change different things on two Macs at the same time, both changes are kept. If you have changed the same password on both, FerrisPass asks which one counts. It also asks about anything else that only you can decide. Otherwise the newer change counts. Either way, the other one is kept among the earlier versions of the entry. Where that is not possible, for a folder for example, FerrisPass says so before you choose.

  FerrisPass does not interrupt you with these questions. "Differences" appears in the sidebar, with the number of open questions. Click it, look at both passwords and choose: "From this Mac" or "From iCloud Drive". If you are not sure, copy one and sign in with it first. Until you have decided, the vault does not sync. You can keep using it, and what you save stays on this Mac until then.

  <img src="./img/getting-started/differences-icloud.png" width="600" alt="The page Differences with both passwords and the question Which password should stay?">

- You can move or rename the file in iCloud Drive. FerrisPass still finds it.
- iCloud Drive is not a backup. What you delete on one Mac is deleted on the others too.

## If something does not work

| What you see | What helps |
|---|---|
| "iCloud Drive is turned off" | Open System Settings, click your name at the top, then "iCloud" and "Drive", and turn it on. FerrisPass notices it automatically. |
| "The name is taken" | There is already a file with this name in the folder, perhaps a copy from another Mac. If it is the same vault, open that one instead of making a second copy. |
| "The file did not arrive from iCloud Drive." | The Mac is offline, or the file is still on its way. Find it in the Finder, and try again once the cloud next to its name is gone. |
| The other Mac does not see the file | macOS needs a while to upload it. Both Macs have to use the same Apple Account. |
| Anything else about the sync | The row "Sync" in the settings of the vault says what is wrong and what helps. |

## End the sync

"Disconnect…" in the settings of the vault ends it. Both files stay, the one on your Mac and the one in iCloud Drive, but changes are no longer passed between them.
