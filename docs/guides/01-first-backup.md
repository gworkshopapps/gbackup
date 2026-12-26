# Your first backup

About five minutes, plus the time the first backup takes to copy.

The first time you open GBackup it walks you through this. Later, press **New backup** for the same steps.

## On a Mac: turn on access first

macOS keeps Photos, Mail, Messages and some other folders locked until you allow GBackup to read them. If that is still off, GBackup shows this page first.

1. Press **Turn on access**. System Settings opens at Full Disk Access, with a small helper beside it.
2. Click **Full Disk Access** if the list is not open yet, then drag the GBackup icon from the helper into the list, or press **+**. If GBackup is already in the list, just switch it on.
3. Press **Done. Reopen GBackup**.

**Skip for now** goes on without it. Those folders are then left out of the backup until you turn access on, which you can do later in **Settings**.

## 1. What to protect

Tick the folders you could not re-create. Documents, Desktop and Pictures are offered; **Add another folder** picks any other.

You can add more later: on the backup's page, **Add another folder** is under the list of folders. The new folder is in the backup from the next one on. With more than one folder, **Remove** beside a folder takes it out again: points in time from before still have it.

## 2. What to leave out

Things most people do not need in a backup are already ticked: installed apps, caches, temporary files. Leave it as it is, or see [What gets left out](10-filters.md).

## 3. Where to keep it

Drives and network shares that are connected right now are listed with their free space. Pick one, or press **Choose another folder**. GBackup makes its own `GBackup` folder there and touches nothing else.

Nothing listed? Plug in a drive or connect to your storage box, then press **Look again**. See [external drive](02-external-drive.md) or [NAS](03-nas.md).

## 4. How often

Daily is right for most people. Leave "Smart" selected for history, and leave fast restore off for now; you can turn it on later ([Fast restore](06-fast-restore.md)).

## 5. Check and create

Look over the summary and press **Create backup**. GBackup shows a **recovery password**. Write it down or save it in a password manager.

> The recovery password is the only way to open the backup if this computer is lost. It is saved in this computer's keychain so you are not asked for it day to day, but that does not help if the computer itself is gone. Nobody, including us, can recover it for you.

## 6. Start the first backup

Press **I saved it. Start the first backup**.

The ring shows the percentage, with the speed and time left beside it. Near the end it says **Sending the last files**: everything has been read, and the last of it is still on its way. 100% means the backup is finished. You can keep working. You can close the window; GBackup stays in the menu bar and keeps going.

If the connection drops or the computer sleeps, nothing is lost. The next run continues from where it stopped and only sends what is missing.

## 7. Prove it works

When it finishes, a green card says **Backup complete**, with how many files are backed up.

A backup with a schedule is then checked by itself once a week, see [Automatic backups](07-automatic.md). To have every stored byte read back, press **Verify**. With a large backup or a slow connection that can take hours.

### What the colors mean

| Color | Status | Meaning |
|---|---|---|
| Green | Protected | The last backup went well. If anything was skipped, it was only locked files of the system itself. |
| Yellow | Backed up, some items skipped | The backup went well, but something that may be yours could not be read, if only one file. |
| Yellow | Far fewer files than before | The last backup holds less than half the files of the one before, or none. A folder may have been emptied, or its drive was not connected. Older points in time still have the files, and none are removed until the files are back or you press **That is right, I removed them**. |
| Yellow | The folders were empty | There was nothing to back up. |
| Yellow | Not backed up yet, or Backup is getting old | There is no backup yet, or the last one is more than 3 days old. |
| Red | Needs attention | The last backup failed. The page says why. |
| Red | The backup has a problem | A check found stored data damaged or missing. Keep your files, press **Back Up Now**, then **Verify**. See below. |

**If the page says "The backup has a problem":**

1. Keep your files on this computer. Delete nothing, neither here nor in the backup.
2. Press **Back Up Now**. Pieces that are missing from the backup are sent again, as long as the files are still on this computer. GBackup does this since version 0.7.17.
3. When the backup is done, press **Verify**. It reads every stored byte. The page stays red until Verify has passed.
4. Still red? Then stored data is damaged, and GBackup cannot repair that. Make a new backup in a new folder, on another drive if you can. Keep the old backup: files that are not damaged can still be restored from it.

For full confidence, also restore one file: see [Getting files back](05-restore.md).

## Renaming or removing a backup later

Each backup in the list on the left has two small buttons next to its name. A right-click on the backup offers the same two.

- **The pencil renames it.** Names use letters, numbers and dashes. Everything already backed up stays with it, and so does its recovery password.

- **The bin removes it.** GBackup asks "Are you sure?" first. The backup stops running and leaves the list. Your own files on the computer are never touched.

In that same dialog you can tick **Also delete the backed-up files**. GBackup then shows, in red, the exact folder it will delete and how many points in time it holds. This cannot be undone: nothing can be restored from that backup afterwards.

Leave the box unticked and the backed-up files stay where they are. You can bring the backup back at any time with **I already have a backup**.

## If something was skipped

When a backup could not read everything, its page shows a **Skipped** figure. Press **See why** to see what was skipped, by name (Photos, Mail, other apps), and why. If access is the reason, the button to turn it on is right there. Everything else is safely backed up.

## Will it fit?

When you choose where the backup goes, GBackup adds up your folders and shows how much is free there. On the backup's page, **Room there** keeps saying how much the backup takes on its destination, how much is free, and how much is still to come. It turns red if what is still to come will not fit.

## Updates

GBackup keeps itself up to date: it looks for a new version each time it opens, installs it in the background, and shows **Restart to update** above Settings. See [Keeping GBackup up to date](15-updates.md).
