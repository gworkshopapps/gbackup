# A recovery drive, and getting going again on a new computer

A recovery drive is a USB drive that holds everything needed to get your files back: a full copy of the backup with all its history, a copy of GBackup, and a page of plain steps. With it you can restore on any Mac or PC with no internet and without your storage box.

Make one when your backup is working, and keep it somewhere other than next to the computer: a drawer at the office, a relative's house, a safe.

## Make one

1. Plug in a USB drive with at least as much free room as your backup uses. (The backup's size is on its page, under **Protected**.)
2. Open GBackup and choose the backup.
3. Press **Make a recovery drive…** and choose the drive.

GBackup makes a folder on it called `GBackup Recovery`. Nothing else on the drive is touched. When it is done, open `START HERE.html` in that folder to see the steps someone would follow.

**Your recovery password is not on the drive.** That is on purpose: anyone who finds the drive cannot open it. Keep the password somewhere else, such as a password manager or a written note in a safe place. The steps page has a line to write it on, for a drive that lives somewhere locked.

To bring the drive up to date later, plug it in and press the button again. Only what is new is copied.

## Get your files back on another computer

1. Install GBackup. A copy is on the recovery drive, in the `GBackup Recovery` folder; you can also download it.
2. Open GBackup and press **I already have a backup**.
3. Choose the drive. GBackup finds the backup on it.
4. Type the recovery password.
5. Press **Browse files** to take back single files or folders, or **Restore all…** for everything, and choose where to put them.

The same button works without a recovery drive: choose the external drive or the storage box share your old computer backed up to.

Automatic backups are off for a backup you connected this way, because the new computer's folders may be different. When you are settled, set up a new backup for the new computer.

## If the whole computer was lost

GBackup protects your files, not the operating system. To be working again:

1. Set the new or repaired computer up the usual way. A Mac reinstalls macOS from its built-in Recovery; a PC uses the Windows setup.
2. Install GBackup and follow the steps above to bring your files back.
3. Install your apps again from where you got them. Apps are left out of backups by default because they can be downloaded again; your documents and each app's settings are kept.

A drive that starts a dead computer by itself and restores it is not something GBackup does today.

## Command line

```
gbackup recovery-drive documents /Volumes/USB     # make or update
gbackup connect /Volumes/USB                      # on the other computer; asks for the password
gbackup restore documents --to ~/Restored
```
