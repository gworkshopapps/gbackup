# Command line and AI agents

Everything the app does is available as `gbackup` commands. The app and the command line share the same settings, so you can mix them.

## Everyday commands

```sh
gbackup status                         # every backup and how healthy it is
gbackup backup documents               # run one now
gbackup backup --all
gbackup snapshots documents            # points in time
gbackup restore documents --to ~/restored
gbackup check documents --full         # verify every stored byte
```

## Setting up

```sh
gbackup plan add documents --source ~/Documents --to /Volumes/Backups/GBackup/documents --schedule daily@02:00
gbackup plan schedule documents every:6h
gbackup plan list
gbackup plan remove documents          # removes the plan, never the backed-up data
```

Extra exclusions: `--exclude '**/*.iso'`. To include build files: `--keep-build-files`.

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
