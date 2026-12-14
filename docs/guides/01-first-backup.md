# Your first backup

About five minutes, plus the time the first backup takes to copy.

The first time you open GBackup it walks you through this. Later, press **New backup** for the same steps.

## 1. What to protect

Tick the folders you could not re-create. Documents, Desktop and Pictures are offered; **Add another folder** picks any other.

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

The ring shows the percentage, with the speed and time left beside it. You can keep working. You can close the window; GBackup stays in the menu bar and keeps going.

If the connection drops or the computer sleeps, nothing is lost. The next run continues from where it stopped and only sends what is missing.

## 7. Prove it works

When it finishes, press **Verify**. This reads the backup back and confirms every stored byte. A backup you have never tested is a hope, not a backup.

For full confidence, also restore one file: see [Getting files back](05-restore.md).
