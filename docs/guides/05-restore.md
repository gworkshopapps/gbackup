# Getting files back

## In the app

**One file or folder.** Select the backup, find the date you want under "Points in time you can restore", and press **Browse files**. Click through the folders, or type part of a name and press **Find**. Press **Restore…** next to what you want and choose where to put it.

**An older version of a file.** In the file browser press **Versions** next to the file. Each row is a different saved version. Press **Restore this version…** on the one you want.

**Everything.** Press **Restore all…** next to a date and choose a folder. A backup of one folder puts that folder's contents there. A backup of several folders puts each one there under its full path, for example `Users/sam/Documents`, so no two can mix.

**A restore never writes over your current files.** If the folder you choose already has files in it, GBackup makes a new folder inside it called "Restored" with today's date and puts the files there. Look through it and copy back what you need.

Rows marked **fast restore** come from the copy on this computer, with no download. All other rows are fetched from the destination.

## From the command line

```sh
gbackup ls documents                                   # top folder of the newest backup
gbackup ls documents "latest:/Users/you/Documents/Taxes"
gbackup find documents invoice                         # by part of the name
gbackup versions documents /Users/you/Documents/Budget.xlsx
gbackup restore documents "latest:/Users/you/Documents/Taxes/2025" --to ~/Desktop/restored
```

`gbackup versions` prints an id for each version; use it in place of `latest` to restore that one. `gbackup snapshots documents` lists every point in time.

## Restoring on a different computer

You need two things: access to wherever the backup lives, and the recovery password.

In the app, press **I already have a backup** (on the welcome page, or on the first page of **New backup**), choose the folder that holds the backup (or a recovery drive), and type the recovery password. **File**, then **Open an existing backup…** does the same. From the command line:

```sh
gbackup connect /Volumes/Backups/GBackup/documents   # asks for its recovery password
gbackup snapshots documents
gbackup restore documents --to ~/restored
```

Connecting to an existing backup never erases it. A wrong password is refused and nothing is changed.

Moving from a Mac or Linux to Windows? Some names are not allowed there. Those files and folders come back under a similar name, and GBackup says how many. On Windows, restored files also get the permissions of the folder you put them in. See [Known limits](16-known-limits.md).

## If GBackup itself is unavailable

The backup is in the open restic format. With the free `restic` tool and your recovery password:

```sh
restic -r /path/to/backup snapshots
restic -r /path/to/backup restore latest --target ~/restored
```
