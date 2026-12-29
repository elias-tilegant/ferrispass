# A vault in SharePoint or OneDrive

A vault is one encrypted file with all your passwords in it. This page shows how to use one that is kept in SharePoint or in somebody's OneDrive, so that several people or several Macs have the same passwords.

FerrisPass keeps a copy of the file on your Mac and syncs it with the one in the cloud. Both are encrypted, and only the master password of the vault opens them. Neither Microsoft nor the administrators of the storage can read what is in it. Without a network, you keep working with the copy on your Mac.

You need a Mac with Apple silicon and macOS 26 or later, and a Microsoft account that can open the file. It can be a personal account or one from work or school.

- [Somebody shares a vault with you](#somebody-shares-a-vault-with-you)
- [Your own vault on another Mac](#your-own-vault-on-another-mac)
- [Share a vault with others](#share-a-vault-with-others)
- [From then on](#from-then-on)
- [If something does not work](#if-something-does-not-work)
- [End the sync](#end-the-sync)

## Somebody shares a vault with you

Ask that person for two things: the link to the file, and the master password of the vault. The master password is not your Microsoft password. A few vaults need a key file as well. If this one does, ask for that too, and have it sent separately from the link.

**1. Open FerrisPass and choose "Join a shared vault".** If you already have a vault, press ⌘O and choose "Join a shared vault…" there.

**2. Paste the link.** The link that "Copy link" gives you in SharePoint or OneDrive works, and so does the address of the file in your browser.

<img src="./img/getting-started/pasted.png" width="345" alt="The page Join a shared vault with a link in its field">

**3. Sign in to Microsoft.** Press "Sign in with the browser". FerrisPass shows a code and opens the page where you type it. "Copy code" puts it on the clipboard. After that, Microsoft asks for your account. You type your Microsoft password only there, never in FerrisPass.

<img src="./img/getting-started/code.png" width="345" alt="The page Enter this code with a code of eight letters and digits">

**4. Check that it is the right vault.** Go back to FerrisPass. It says what the vault is called and where it is kept. If that is what you expect, press "Use this one".

<img src="./img/getting-started/found.png" width="345" alt="The page Is this the right one with the name of the vault, its place and the account">

**5. Type the master password of the vault.** If there is a key file, choose it with "Choose key file…". That is all. From then on you need only that password, or Touch ID if you turn it on.

If you have no link, press "I don't have a link" in step 2. After the sign-in FerrisPass lists the vaults your account has access to.

## Your own vault on another Mac

Your vault is on one Mac so far, and you want it on a second one as well. FerrisPass puts an encrypted copy in your OneDrive, and the other Mac gets it from there. The same works with [iCloud Drive](./getting-started-icloud.md), without a Microsoft account.

**1. Open the settings with ⌘, and choose your vault under "Vaults".** Next to "Sync" press "Set up…".

<img src="./img/getting-started/vault.png" width="600" alt="The page of a vault in the settings with the button Set up in the row Sync">

**2. Choose "OneDrive" and sign in** with the code, as in step 3 above.

**3. Press "Create the copy".** Before that, the page says where the copy will be: in the folder "FerrisPass" of your OneDrive. Your file stays where it is.

<img src="./img/getting-started/onedrive-plan.png" width="345" alt="The page A copy in your OneDrive, which says what stays here and what will be there">

**4. Continue on the other Mac.** The last page has the steps for it and the link to the file. Send the link to yourself, choose "Join a shared vault" on the other Mac and paste it. This works the same for a vault that nobody else uses.

<img src="./img/getting-started/onedrive-done.png" width="345" alt="The page Up to date with the steps for the other Mac">

You can come back to these steps at any time: in the settings of the vault, "Open it on another Mac".

## Share a vault with others

Everybody who shares a vault uses the same master password and sees everything in it. So keep your personal passwords in another vault.

1. Put the vault file where the others can open it. If it is in your OneDrive already, share the file there. For a library in SharePoint, upload it in the browser. "Show in Finder" in the settings of the vault shows you the file. Its name ends in `.kdbx`.
2. Share it like any other file, and allow the others to edit it. Somebody who can only view it gets your changes but cannot send any.
3. Send them the link. Tell them the master password another way, for example on the phone.
4. If you have uploaded the file yourself, join it too, with the same link. Then remove the vault you had before from the list, with "Stop showing this vault" in its settings. Its file stays, but nothing you change in it would reach the others.

When somebody leaves, take away their access to the file, change the master password and tell the others the new one. They may still have a copy that opens with the old one, so the passwords in it have to be changed as well. "When someone leaves" on the Security page lists them.

## From then on

- What you save is uploaded to SharePoint or OneDrive right away. Without a network, it is uploaded automatically later.
- FerrisPass checks for changes by others when you unlock the vault and then every 15 minutes, or as often as you choose in the settings of the vault. "Sync now" (⌘R) does it at once.
- If two people change different things at the same time, both changes are kept. If both have changed the same password, FerrisPass asks which one counts. It also asks about anything else that only you can decide. Otherwise the newer change counts. Either way, the other one is kept among the earlier versions of the entry. Where that is not possible, for a folder for example, FerrisPass says so before you choose.

  FerrisPass does not interrupt you with these questions. "Differences" appears in the sidebar, with the number of open questions. Click it, look at both passwords and choose: "From this Mac" or "From SharePoint". If you are not sure, copy one and sign in with it, or ask the others who changed it. Until you have decided, the vault does not sync on your Mac. Your answer applies to everybody who uses the vault.

  <img src="./img/getting-started/differences-sharepoint.png" width="600" alt="The page Differences with both passwords and the question Which password should stay?">

- Now and then Microsoft asks you to sign in again. "Sign-in needed" then appears at the bottom of the sidebar. Click it and use the same account as before. Until then your changes are only on your Mac, but nothing is lost.

## If something does not work

| What you see | What helps |
|---|---|
| "FerrisPass cannot use this link." | The link has to lead to the file of the vault, not to a folder. In SharePoint or OneDrive, use "Copy link" on the file itself. |
| "You have no access here" | You have signed in with a different account from the one the vault was shared with, or it has not been shared with you yet. "Use a different account" lets you sign in again. |
| "Code expired" | A code is valid for about 15 minutes. Press "Get a new code". |
| "Need admin approval" on the Microsoft page, or Microsoft refuses the sign-in without giving a reason | Your organization has to allow FerrisPass first. Press "Get help with signing in" under the code. It has a message for your IT department that you can copy, with the ID of the app and the permissions it needs. |
| The vault is not in the list | Microsoft sometimes needs a while to list a file that was just shared. A link works at once. |
| "This account isn't allowed to search" | Some accounts cannot search for files. Use a link. |
| The master password is wrong | You need the master password of the vault, not your Microsoft password. Ask the person who shares the vault. Nobody else has it, and nobody can reset it. |
| "Sign-in needed" | Click it and sign in with the same account as before. |
| Anything else about the sync | The row "Sync" in the settings of the vault says what is wrong and what helps. |

## End the sync

"Disconnect…" in the settings of the vault ends it. Both files stay, the one on your Mac and the one in the cloud, but changes are no longer passed between them. The Microsoft sign-in is deleted from this Mac, unless another vault still needs it.

## For administrators

FerrisPass signs in with a [device code](https://learn.microsoft.com/entra/identity-platform/v2-oauth2-device-code). It asks for the delegated permissions `Files.ReadWrite.All` and `offline_access`, so it can only do what the person who has signed in can do. The narrower `Files.ReadWrite` does not cover SharePoint. An administrator may have to consent once for the organization, and a Conditional Access policy can block device codes. The ID of the app is on the page "Get help with signing in" and in [`src/sync/auth.rs`](../src/sync/auth.rs).

The [security contract](security-contract.md#sync) says where the sign-in is kept and what leaves the Mac, and [SECURITY.md](../SECURITY.md) says what FerrisPass cannot protect against.
