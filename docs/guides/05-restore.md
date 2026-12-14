# Getting files back

## In the app

1. Select the backup in the left column.
2. Under "Points in time you can restore", find the date you want. The newest is at the top.
3. Press **Restore…** and choose a folder to restore into.

**Restore into a new, empty folder**, not on top of your current files. Then look through it and copy back what you need. This way a restore can never overwrite newer work.

Rows marked **fast restore** come from the copy on this computer, with no download. Rows marked **download** are fetched from the destination.

## One file or folder

From the command line you can restore just part of a backup:

```sh
gbackup restore documents "latest:/Users/you/Documents/Taxes/2025" --to ~/Desktop/restored
```

Use `gbackup snapshots documents` to see the points in time and their ids, and use an id in place of `latest` for an older one.

## Restoring on a different computer

You need two things: access to wherever the backup lives, and the recovery password.

```sh
gbackup plan add documents --source ~/Documents --to /Volumes/Backups/GBackup/documents
# GBackup sees the existing backup and asks for its recovery password
gbackup snapshots documents
gbackup restore documents --to ~/restored
```

Creating a plan that points at an existing backup never erases it. A wrong password is refused and nothing is changed.

## If GBackup itself is unavailable

The backup is in the open restic format. With the free `restic` tool and your recovery password:

```sh
restic -r /path/to/backup snapshots
restic -r /path/to/backup restore latest --target ~/restored
```
