# Your first backup

About five minutes, plus the time the first backup takes to copy.

## 1. Open GBackup and press "New backup"

## 2. What to back up

Press **Add folder** and choose the folder you care about most, for example Documents. You can add more than one.

Leave "Skip files that can be re-created" ticked unless you know you need them.

## 3. Where the backup goes

Press **Choose** and pick the drive or network share to keep the copy on. GBackup makes its own `GBackup` folder there and does not touch anything else on that drive.

Not sure where? See [external drive](02-external-drive.md) or [NAS](03-nas.md).

## 4. Fast restore (optional)

Skip this for now. You can turn it on later. See [Fast restore](06-fast-restore.md).

## 5. Press "Create backup"

GBackup shows a **recovery password**. Write it down or save it in a password manager.

> The recovery password is the only way to open the backup if this computer is lost. It is saved in this computer's keychain so you are not asked for it day to day, but that does not help if the computer itself is gone. Nobody, including us, can recover it for you.

## 6. Press "Back Up Now"

The ring shows the percentage, with the speed and time left beside it. You can keep working. You can close the window; GBackup stays in the menu bar and keeps going.

If the connection drops or the computer sleeps, nothing is lost. The next run continues from where it stopped and only sends what is missing.

## 7. Prove it works

When it finishes, press **Verify**. This reads the backup back and confirms every stored byte. A backup you have never tested is a hope, not a backup.

For full confidence, also restore one file: see [Getting files back](05-restore.md).
