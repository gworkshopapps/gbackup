# Command line

Everything the app does is available as `gbackup` commands. The app and the command line share the same settings, so you can mix them.

## Everyday commands

```sh
gbackup status                         # every backup and how healthy it is
gbackup backup documents               # run one now
gbackup backup --all
gbackup snapshots documents            # points in time
gbackup ls documents                   # look inside the newest backup
gbackup find documents invoice         # find a file by name
gbackup versions documents <path>      # every saved version of one file
gbackup restore documents --to ~/restored
gbackup check documents --full         # verify every stored byte
gbackup logs                           # what happened, and what went wrong
```

## Setting up

```sh
gbackup plan add documents --source ~/Documents --to /Volumes/Backups/GBackup/documents --schedule daily@02:00
gbackup plan schedule documents every:6h
gbackup plan list
gbackup plan rename documents papers   # a new name; its backups and password stay with it
gbackup plan share papers --add smb://192.168.0.2/Backups   # another address for its network share
gbackup plan remove papers             # removes the plan, never the backed-up data
```

Folders later on: `gbackup plan folders documents --add ~/Music`, or `--remove`. Developer build files: `gbackup plan filter documents --on build-files`, or `--off`.

Extra exclusions: `--exclude '**/*.iso'`. To include build files: `--keep-build-files`.

A backup that already exists, and a copy to keep somewhere safe:

```sh
gbackup connect /Volumes/USB                   # use a backup made on another computer; asks for its password
gbackup recovery-drive documents /Volumes/USB  # full copy, the app and the steps, on a USB drive
gbackup reconnect documents                    # bring back a network share that dropped
```

## When something goes wrong

GBackup keeps a plain-text log of every backup, restore, verify and clean-up: when it started, each step, connection retries, warnings, and the full error if it failed. Passwords and storage credentials are never written to it.

```sh
gbackup logs              # the last 60 lines
gbackup logs -n 300
gbackup logs --path       # where the file is
```

In the app, **Settings** and a running backup's page have **Open the log**, and **Report a bug** (also at the bottom left) copies the version, your system and the recent log so you can paste them into a report.

## For scripts and AI agents

Add `--json` to any command for structured output on standard output. Progress and notes go to standard error, so the JSON stays clean. `--quiet` turns progress off. A command ends with 0 when it went well, with 1 when it did not, and `check` with 2 when it found a problem in the backup.

```sh
gbackup --json status
gbackup --json --quiet backup documents
```

Exit codes: `0` success, `1` failure, `2` a verify found problems.

For unattended machines with no keychain, give the password through the environment:

```sh
export GBACKUP_PASSWORD='the recovery password'
export GBACKUP_NO_KEYCHAIN=1
```

`GBACKUP_HOME` moves the settings folder, which is useful for tests and containers.

`gbackup run-due` is the one command an agent or scheduler needs to call regularly: it runs what is due and reports, per plan, `backed_up`, `not_due`, `held` (with the reason) or `failed`.

## Updating

```sh
gbackup update --check   # is there a newer version?
gbackup update           # install it over this one
```

See [Keeping GBackup up to date](15-updates.md).

## Safe by design for automation

- Old points in time are removed only by the history rule you chose for the backup (`gbackup plan keep`), after a backup or with `gbackup cleanup`. `gbackup cleanup --preview` shows what a rule would remove without removing anything. A backup that could not read some files, or that suddenly holds far fewer files than the last one, removes nothing.
- `fast-restore disable --delete` removes only the local copy, and refuses if that folder holds anything besides it, or is where a backup is kept.
- `restore` writes into a new or empty folder. To restore over a folder that has files, and replace them with the backed-up versions, add `--overwrite`.
- `plan remove` leaves the backed-up data and its recovery password in place. `--forget-password` also deletes the password from the keychain. A new backup with the same name does not write over it: the earlier password stays in the keychain as `papers (until <date>)`.
- Only one program works on a backup at a time: a second `gbackup backup` of the same plan, or the app, is told it is busy and stops.
- A generated recovery password is shown only at a terminal, never in piped output or `--json`.
- Creating a plan against an existing backup reuses it and never wipes it.
- An interrupted backup can simply be run again.

## AI assistants

`gbackup mcp` serves the Model Context Protocol, so an AI assistant can work with your backups. See [Using GBackup with an AI assistant](11-ai-assistants.md).
