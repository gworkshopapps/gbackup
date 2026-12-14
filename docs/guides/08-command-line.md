# Command line and AI agents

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
gbackup plan remove documents          # removes the plan, never the backed-up data
```

Extra exclusions: `--exclude '**/*.iso'`. To include build files: `--keep-build-files`.

## When something goes wrong

GBackup keeps a plain-text log of every backup, restore, verify and clean-up: when it started, each step, connection retries, warnings, and the full error if it failed. Passwords and storage credentials are never written to it.

```sh
gbackup logs              # the last 60 lines
gbackup logs -n 300
gbackup logs --path       # where the file is
```

In the app, **Settings** has **Open the log**, and **Report a bug** (also at the bottom left) copies the version, your system and the recent log so you can paste them into a report.

## For scripts and AI agents

Add `--json` to any command for structured output on standard output. Progress and notes go to standard error, so the JSON stays clean. `--quiet` turns progress off.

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

## Safe by design for automation

- No command deletes backed-up data except `fast-restore disable --delete`, which removes only the local copy and refuses if the folder does not look like one.
- Creating a plan against an existing backup reuses it and never wipes it.
- An interrupted backup can simply be run again.

## MCP server for AI assistants

`gbackup mcp` speaks the Model Context Protocol over standard input/output, so an AI assistant can check on and run your backups directly.

Add it to your MCP client's configuration:

```json
{ "mcpServers": { "gbackup": { "command": "gbackup", "args": ["mcp"] } } }
```

Tools it offers: `status`, `backup`, `run_due`, `snapshots`, `browse`, `find`, `file_versions`, `restore`, `verify`, `fast_restore_preview`.

What an assistant can and cannot do through it:

- It can read status, run backups and verify them. These are safe at any time.
- It can restore, but only into a new or empty folder. A restore through MCP refuses to write into a folder that already has files.
- It cannot create, change or remove plans, and it never sees the recovery password.
