# A vault in SharePoint or OneDrive

A vault is one encrypted file with all your passwords in it. This page shows how to use one that is kept in SharePoint or in somebody's OneDrive, so that several people or several Macs have the same passwords.

FerrisPass keeps a copy of the file on your Mac and syncs it with the one in the cloud. Both are encrypted, and only the master password of the vault opens them. Microsoft cannot read what is in it, and neither can whoever looks after the storage. If the network is down, you go on with the copy on your Mac.

You need a Mac with Apple Silicon and macOS 26 or later, and a Microsoft account that can open the file. An account from work or school is as good as one of your own.

- [Somebody shares a vault with you](#somebody-shares-a-vault-with-you)
- [Your own vault on another Mac](#your-own-vault-on-another-mac)
- [Share a vault with others](#share-a-vault-with-others)
- [From then on](#from-then-on)
- [If something does not work](#if-something-does-not-work)
- [End the sync](#end-the-sync)

## Somebody shares a vault with you

Ask that person for two things: the link to the file, and the master password of the vault. The master password is not the one of your Microsoft account. A few vaults need a key file as well. Then ask for that too, and have it sent another way than the link.

**1. Open FerrisPass and choose "Join a shared vault".** If you already have a vault, press ⌘O and choose "Join a shared vault…" there.

**2. Paste the link.** The link that "Copy link" gives you in SharePoint or OneDrive works, and so does the address of the file in your browser.

<img src="./img/getting-started/pasted.png" width="345" alt="The page Join a shared vault with a link in its field">

**3. Sign in to Microsoft.** Press "Sign in with the browser". FerrisPass shows a code and opens the page where you type it. "Copy code" puts it on the clipboard. After the code, Microsoft asks for your account. You type your Microsoft password only there, never in FerrisPass.

<img src="./img/getting-started/code.png" width="345" alt="The page Enter this code with a code of eight letters and digits">

**4. Look whether it is the right vault.** Come back to FerrisPass. It says what the vault is called and where it is kept. If that is what you expect, press "Use this one".

<img src="./img/getting-started/found.png" width="345" alt="The page Is this the right one with the name of the vault, its place and the account">

**5. Type the master password of the vault.** If there is a key file, choose it with "Choose key file…". That is all. The next time you need only that password, or Touch ID if you turn it on.

If you have no link, press "I don't have a link" in step 2. After the sign-in FerrisPass lists the vaults your account has access to.

## Your own vault on another Mac

Your vault is on one Mac so far, and you want it on a second one as well. FerrisPass puts an encrypted copy in your OneDrive, and the other Mac gets it from there. The same works with [iCloud Drive](./getting-started-icloud.md), without a Microsoft account.

**1. Open the settings with ⌘, and choose your vault under "Vaults".** Next to "Sync" press "Set up…".

<img src="./img/getting-started/vault.png" width="600" alt="The page of a vault in the settings with the button Set up in the row Sync">

**2. Choose "OneDrive" and sign in** with the code, as in step 3 above.

**3. Press "Create the copy".** Before that, the page says where the copy will be: in the folder "FerrisPass" of your OneDrive. Your file stays where it is.

<img src="./img/getting-started/onedrive-plan.png" width="345" alt="The page A copy in your OneDrive, which says what stays here and what will be there">

**4. Go on at the other Mac.** The last page has the steps for it and the link to the file. Send the link to yourself, choose "Join a shared vault" there and paste it. This is also right for a vault that is only yours.

<img src="./img/getting-started/onedrive-done.png" width="345" alt="The page Up to date with the steps for the other Mac">

You can come back to these steps at any time: in the settings of the vault, "Open it on another Mac".

## Share a vault with others

Everybody who shares a vault has the same master password and sees all of it. So keep your own passwords in another vault.

1. Put the file of the vault where the others can get to it. If it is in your OneDrive already, share the file there. For a library in SharePoint, upload it in the browser. "Show in Finder" in the settings of the vault leads to the file. It ends in `.kdbx`.
2. Share it like any other file, and let the others edit it. Somebody who may only view it gets your changes but cannot send any.
3. Send them the link. Tell them the master password another way, for example on the phone.
4. If you have uploaded the file yourself, join it too, with the same link. Then remove the one you had before from the list: "Stop showing this vault" in its settings. Its file stays, but nothing you change in it would reach the others.

When somebody leaves, take away their access to the file, change the master password and tell the others the new one. They may still have a copy that opens with the old one, so the passwords in it have to be changed as well. "When someone leaves" on the page "Security" lists them, in the order that matters.

## From then on

- What you save goes to SharePoint or OneDrive right away. If there is no network, it goes there later by itself.
- FerrisPass looks for the changes of others every 15 minutes, or as often as you choose in the settings of the vault. "Sync now" (⌘R) does it at once.
- If two people change different things at the same time, both changes are kept. If both have changed the same password, FerrisPass asks which one counts. It also asks about anything else that only you can decide. Otherwise the newer change counts. Either way, the other one stays among the earlier versions of the entry. Where it cannot, for a folder for example, FerrisPass says so before you choose.

  Nothing opens by itself. "Differences" then stands in the sidebar, with the number of open questions. Click it, look at both passwords and choose: "From this Mac" or "From SharePoint". If you are not sure, copy one and sign in with it, or ask the others who changed it. Until you have decided, the vault does not sync on your Mac. Your answer counts for everybody who uses the vault.

  <img src="./img/getting-started/differences-sharepoint.png" width="600" alt="The page Differences with both passwords and the question Which password should stay?">

- Microsoft asks you to sign in again now and then. "Sign-in needed" then stands at the foot of the sidebar. Press it and use the same account as before. Until then what you change is only on your Mac, and nothing is lost.

## If something does not work

| What you see | What helps |
|---|---|
| "FerrisPass cannot use this link." | The link has to lead to the file of the vault, not to a folder. Use "Copy link" at the file in SharePoint or OneDrive. |
| "You have no access here" | You have signed in with another account than the one the vault was shared with, or it was not shared with you yet. "Use a different account" lets you sign in again. |
| "Code expired" | A code is good for about 15 minutes. Press "Get a new code". |
| "Need admin approval" on the page of Microsoft, or it refuses the sign-in without a reason | Your organization has to allow FerrisPass first. Press "Get help with signing in" under the code. There is a text for your IT that you can copy, with the ID of the app and the permissions it needs. |
| The vault is not in the list | Microsoft sometimes needs a while to find a file that was just shared. A link works at once. |
| "This account isn't allowed to search" | Some accounts have no search. Use a link. |
| The master password is wrong | It is the one of the vault, not the one of your Microsoft account. Ask the person who shares the vault. Nobody else has it, and nobody can reset it. |
| "Sign-in needed" | Press it and sign in with the same account as before. |
| Anything else about the sync | The row "Sync" in the settings of the vault says what is wrong and what helps. |

## End the sync

"Disconnect…" in the settings of the vault ends it. Both files stay, the one on your Mac and the one in the cloud, but they no longer get each other's changes. The sign-in to Microsoft is deleted on this Mac, unless another vault still needs it.

## For whoever manages the accounts

FerrisPass signs in with a [device code](https://learn.microsoft.com/entra/identity-platform/v2-oauth2-device-code). It asks for the delegated permissions `Files.ReadWrite.All` and `offline_access`, so it can only do what the person who has signed in can do. The narrower `Files.ReadWrite` does not cover SharePoint. An organization may have to consent once, and a rule for conditional access can block device codes. The ID of the app is on the page "Get help with signing in" and in [`src/sync/auth.rs`](../src/sync/auth.rs).

[SECURITY.md](../SECURITY.md) says where the sign-in is kept, what leaves the Mac and what FerrisPass does not protect against.
