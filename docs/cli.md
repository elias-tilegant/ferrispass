# The command line tool

`ferrispass-cli` reads and changes KeePass vaults without the app. It opens no window of its own, and only `sync now` uses the network. This page explains how it works. `ferrispass-cli <command> --help` lists the arguments of each command.

## Installation

The tool is part of the app. Choose **FerrisPass → Install Command ferrispass-cli…** in the menu bar. macOS asks for an administrator's password, and then FerrisPass creates `/usr/local/bin/ferrispass-cli` as a symbolic link to the signed program in the app. So an update of FerrisPass updates the command too. If another file or link is already at that place, FerrisPass leaves it alone.

Once the command is installed, the menu item is gone and **Settings → General → Terminal** has a **Remove…** button. It removes only the link. `ferrispass-cli --version` shows whether the command works.

## Commands

```text
vault info
group list | create | rename | move | trash | restore
entry list | search | get | secret | create | update | move | favorite | trash | restore
run --id UUID [--secret-fd FD:FIELD]... [--env NAME=FIELD]... -- PROGRAM [ARGUMENTS]
launch sap
sync status | now
```

Every command needs `--vault FILE`, and `--key-file FILE` as well if the vault has a key file. In the examples on this page, replace `UUID` with the ID of an entry or a group, which `entry list` and `group list` show.

## Unlocking

In a terminal, the tool uses Touch ID if you have turned it on for this vault in the app and the sensor can be reached. Otherwise it asks for the master password without showing it.

If stdin is not a terminal, for example because you pipe JSON into the command, the tool does not use Touch ID automatically. In a terminal window it still asks for the master password there. Without one, for example in a background job, it fails. A script should therefore say how to unlock:

- `--touch-id` asks for Touch ID and fails if you cancel or the sensor cannot be reached. With `--allow-device-passcode` it also accepts the password of your macOS account. You need that when your MacBook is closed.
- `--no-touch-id` never asks for Touch ID.
- `--master-password-fd FD` reads the master password from a file descriptor, 3 or higher. The tool never accepts it in an argument or an environment variable.

This works in zsh and bash. `read` waits for the password without showing it, and the tool gets it without a file:

```sh
(read -rs master &&
  ferrispass-cli --vault ~/Private.kdbx --master-password-fd 3 vault info 3< <(printf '%s' "$master"))
```

If a vault takes so much time or memory to unlock that the app asks you first, agree there once. Until then the tool does not open it.

## Reading

```sh
ferrispass-cli --vault ~/Private.kdbx entry list
ferrispass-cli --vault ~/Private.kdbx entry search github
ferrispass-cli --vault ~/Private.kdbx entry get --id UUID
ferrispass-cli --vault ~/Private.kdbx entry secret --id UUID --field password --reveal
```

`entry search` looks in the title, the user name and the address. `entry list` and `entry search` leave out the trash unless you add `--include-trash`.

Entries are printed without passwords, one-time codes, the keys behind those codes and the values of protected custom fields. `entry secret` prints a password, a one-time code or a protected custom field, and only with `--reveal`. `--field` is `password`, `totp` for the current one-time code, or `custom:KEY` for a protected custom field.

A secret is printed only to a terminal. If stdout is a pipe or a file, `entry secret` fails with `reveal_needs_terminal` and prints nothing. To use a secret in a script, pass it to the program that needs it with `run`.

## Handing a secret to a program

`run` starts a program and gives it secrets of one entry on file descriptors. The script that calls `run` never sees them. They are in no argument and no file, and in no environment variable unless you choose [`--env`](#programs-that-cannot-read-a-descriptor).

```sh
ferrispass-cli --vault ~/Private.kdbx run --id UUID --secret-fd 3:custom:API_TOKEN -- node server.js
```

Here `server.js` finds the protected custom field `API_TOKEN` on descriptor 3 and reads it like a file:

```js
const token = require("node:fs").readFileSync(3, "utf8");
```

In a shell script that is `token=$(cat <&3)`, in Python `open(3).read()`. The fields are the same as for `entry secret`, and each can have its own descriptor, from 3 to 255: `--secret-fd 3:password --secret-fd 4:totp`.

`run` checks the command line before it unlocks anything, and closes the vault before it starts the program. It starts the program directly, not through a shell, and leaves it stdin, stdout and stderr. So it can also start an MCP server that talks over stdio:

```json
{
  "mcpServers": {
    "tickets": {
      "command": "ferrispass-cli",
      "args": ["--vault", "/Users/nora/Private.kdbx", "--touch-id",
               "run", "--id", "UUID", "--secret-fd", "3:custom:API_TOKEN",
               "--", "node", "server.js"]
    }
  }
}
```

The Touch ID prompt says which kind of secret goes to which program:

> Give node a custom field of entry 1b4e28ba-2fa1-11d2-883f-0016d3cca427 from Private.kdbx

It shows the UUID because the vault is still locked at that moment and the title is not known. The program and the vault appear by their file names if these are 1 to 40 characters from `A-Z a-z 0-9 . _ -`, otherwise as "a program" and "a vault". Nothing else from the command line is in the prompt, so a script cannot put its own words there.

The program does not get the descriptor you named with `--master-password-fd`. If that descriptor is not open, `run` fails before it unlocks anything.

If `run` fails with exit code 7 after unlocking, it may have run out of descriptors. It needs a few free numbers above the highest one you name, and a macOS shell allows 256 by default. Use low numbers, or run `ulimit -n 1024` first.

### Programs that cannot read a descriptor

Some programs accept a secret only in an environment variable. For those there is `--env NAME=FIELD`:

```sh
ferrispass-cli --vault ~/Private.kdbx run --id UUID --env GITHUB_TOKEN=password -- gh repo list
```

The program gets the variable, and the shell that started `run` does not. But programs running as your user can read another program's environment, and the program passes it on to everything it starts. `run` prints a warning about this to stderr before the program starts, once for each variable:

```text
warning: GITHUB_TOKEN is set only for this program, not exported, and readable by programs running as your user
```

You can combine `--secret-fd` and `--env`, but each field goes to the program only once.

### Signals and exit code

`run` passes SIGINT and SIGTERM on to the program and waits for it to end. Then it exits with the program's exit code, or with 128 plus the number of the signal that ended it. If you press Ctrl+C in a terminal, the program gets the signal twice, once from the terminal and once from `run`.

## Changing a vault

A command that changes something only says what it would do. Add `--commit` to do it:

```sh
printf '%s' '{"title":"Example","username":"nora","url":"https://example.org"}' |
  ferrispass-cli --vault ~/Private.kdbx entry create --group-id UUID --commit

printf '%s' '{"url":null,"tags":["home"]}' |
  ferrispass-cli --vault ~/Private.kdbx entry update --id UUID --commit

ferrispass-cli --vault ~/Private.kdbx entry trash --id UUID --commit
```

`entry create` and `entry update` read JSON from stdin, or from the descriptor you name with `--input-fd`:

| Name | Value |
|---|---|
| `title` | a string, required for a new entry and never empty |
| `username`, `password`, `url`, `notes` | a string each |
| `otp` | the key for one-time codes, or an `otpauth://` address |
| `tags` | a list of strings |
| `custom_fields` | a list of objects such as `{"key":"API_TOKEN","value":"...","protected":true}` |

Any other name is refused. In an update, what you leave out stays as it is, and `null` clears it. `tags` and `custom_fields` replace the whole list.

The tool saves the way the app does: it replaces the file as a whole, under a lock, and only if nobody has changed it in the meantime. `trash` moves entries and groups to the Recycle Bin, and `restore` brings them back. No command deletes anything for good.

## Signing in to SAP GUI

`launch sap` starts SAP GUI and signs in with one entry:

```sh
ferrispass-cli --vault ~/Private.kdbx launch sap --id UUID
```

The entry needs a password and the custom fields `SAP_HOST` and `SAP_INSTANCE`. `SAP_USER`, `SAP_LANG`, `SAP_CLIENT` and `SAP_EXPERT` are optional. Without `SAP_USER`, the user name of the entry is used.

SAP GUI gets the password in a temporary file that only your macOS account can read. The command waits ten seconds for SAP GUI to read the file, deletes it and then returns. Ctrl+C deletes it too and exits with 130.

## Syncing

You connect a vault to SharePoint, OneDrive or iCloud Drive in the app. After that, `sync status` says how it is connected. It does not unlock the vault and does not use the network.

`sync now` takes two steps. The first call downloads the copy in the cloud, compares it with yours and changes neither. The second one, with `--commit` and the `plan_token` of the first, carries out the plan if both copies are still the same:

```sh
ferrispass-cli --vault ~/Private.kdbx --format json sync now
ferrispass-cli --vault ~/Private.kdbx --format json sync now --commit --plan-token 'v1:...'
```

If a copy has changed since the plan was made, the command stops and you need a new plan. When that happens during the upload, the merged vault may already be saved on the Mac. The next sync uploads it.

### Conflicts

[Saving and syncing](how-it-works/saving-and-syncing.md) describes how two copies are merged and when a change becomes a conflict. If the plan has the `status` `conflict`, answer all its conflicts in the second call, on stdin or on the descriptor you name with `--input-fd`:

```sh
printf '%s' '{"resolutions":[
    {"entry_id":"UUID","keep":"remote"},
    {"group_id":"UUID","keep":"local"}
  ],
  "metadata":"local"}' |
  ferrispass-cli --vault ~/Private.kdbx --format json sync now --commit --plan-token 'v1:...'
```

`local` is the copy on the Mac, `remote` the one in the cloud. Each entry in `conflicts` and each group in `group_conflicts` needs one answer. `metadata` is needed only if the plan has a `metadata_conflict`, which is about the settings of the vault. If an answer is missing or does not belong to the plan, the command fails and changes nothing. In the plan, `fields` names what differs. It never contains a secret.

The side of an entry that you do not keep stays among the earlier versions of the entry, unless the vault keeps none. Groups and settings have no earlier versions, so there the other side is lost.

### Settled without an answer

`sync now` settles two cases that the app asks about, so that a script does not have to stop:

- If both copies have changed the password or another secret of an entry, and both times are known, the later one is taken.
- If one copy has changed or moved an entry and the other has deleted it for good, the entry is kept. The same goes for a group that was taken out of the trash in one copy and deleted in the other.

The plan and the result list each of them under `settled`:

```json
"settled":[{"entry_id":"UUID","fields":["Password"],"keep":"remote",
  "reason":"changed in both copies, the later one is taken",
  "other_in_history":true}]
```

The later secret is not always the right one, because a clock can be wrong. To decide yourself, add `--ask-all` to both calls. These cases are then conflicts like the others. One that was deleted says in which copy, under `deleted`, and if you keep that side, it goes to the trash.

## Output and exit codes

With `--format json`, a result goes to stdout and an error to stderr:

```json
{"schema":"ferrispass-cli/v1","ok":true,"data":{}}
{"schema":"ferrispass-cli/v1","ok":false,"error":{"code":"not_found","message":"..."}}
```

A script should check the exit code and the `code` of the error, never the text of the message. Two things on stderr are always plain text: a wrong command line, which ends with 2, and warnings.

| Exit code | Meaning |
|---:|---|
| 0 | success |
| 2 | wrong command line, or `--vault` is missing |
| 3 | the vault could not be unlocked |
| 4 | the entry or the secret was not found |
| 5 | the vault or its copy in the cloud has changed, the sync plan is out of date, or another FerrisPass is using the sync settings (`sync_busy`: wait and try again) |
| 6 | invalid input, or the vault is not connected to a cloud |
| 7 | reading, saving, the network or the start of a program failed |
| 8 | the command was carried out, but its result could not be written to stdout |

Only `entry get`, `entry secret`, `entry update`, `run` and `launch sap` report an unknown UUID as 4. The other commands report it as 6, with `validation_failed`.

After an 8, a change made with `--commit` is in the vault. Read the vault before you repeat the command.

Once `run` has started the program, the exit code is the program's own and can be any of these numbers.

## For scripts and agents

- Use `--format json`, and name entries by UUID, not by title.
- Pass a secret to the program that needs it with `run --secret-fd`. Use `--env` only if the program cannot read a descriptor.
- Unlock with `--touch-id`, or pass the master password with `--master-password-fd`.
- Run a change or a sync without `--commit` first and read what it would do.
