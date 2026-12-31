# Known limits

What GBackup does not do, and what has not been tested yet. As of version 0.7.30.

## Your password

- **A lost recovery password cannot be replaced.** While you still have the computer that made the backup, the backup's page has **Show recovery password**. Without that computer and without the password, nobody can open the backup, including us. Write it down and keep it away from the computer.

## Damage to the backup

- **Damaged data is found, not repaired.** Pieces that are missing from the backup are sent again by the next backup, as long as the files are still on your computer. Pieces that are there but damaged stay damaged. So do the small files that hold the backup together: a damaged point in time is lost, the others are not touched by it. If the backup's only key file is damaged, a computer cannot open the backup any more. What to do then is under [What the colors mean](01-first-backup.md#what-the-colors-mean).
- **The weekly check reads only a part of the backup.** **Verify** reads all of it.

## What is in a backup

- **Files, not the whole system.** GBackup cannot start a dead computer or put back Windows, macOS or Linux. See [A recovery drive, and getting going again on a new computer](12-recovery-drive.md).
- **Some things are left out on purpose,** such as installed apps, caches and temporary files. See [What gets left out](10-filters.md).
- **Mac: old fonts and custom icons in backups made before version 0.7.28** can be incomplete in those older points in time ("resource forks" over 4 KB). Points made since then have them whole, as long as the files were still on the Mac. Do not restore such an old point over files you still have (`gbackup restore --overwrite`): it replaces a whole font or icon with the incomplete one. Restore into a new folder.
- **Files that are in use.** A file another program keeps locked is skipped, and shown under **Skipped**. A file that changes while it is being read, such as a database or a virtual machine, may be stored half old and half new. Close such programs before the backup.
- **On Windows, a restore does not bring back file permissions.** The files get the permissions of the folder you restore them to. A file only you could open may then be open to others who use the computer, so restore private files into a folder only you can open. The marks "hidden" and "read-only", and extra data some programs attach to a file (alternate data streams), are not brought back either. The contents of the files are complete.
- **Some names change on another system.** Windows and many USB sticks do not allow names such as `Re: offer.txt`. Such a file or folder is restored under a similar name, `Re_ offer.txt`, and GBackup says how many there were. In the backup the name stays as it was.
- **A restore over a folder that is cut off by force** (the computer switched off, the program ended) can leave files and links it had moved out of the way beside their place, under hidden names that end in `.gbackup-aside`. Nothing in them is lost. A restore that fails by itself puts them back.
- **Links to other files** (symbolic links) are left out on Windows, and on drives that cannot hold them. GBackup says how many. The files they point to are restored if they are in the backup.

## Where a backup can go

- **Two backups or two computers in one folder: give each its own folder, until a later version says that sharing is safe.** In rare cases, when both are at work at the same moment, points in time may not restore, mostly the newest one, in some cases older ones too. To check a backup you already have in a shared folder, press **Verify** once (at the command line: `gbackup check <name> --full`). When it finds a problem, the backup's page says what to do. Two computers whose backups have the same name in one folder also share the rule for how much history is kept: one can remove older points in time of the other.
- **Backups made by other programs cannot be opened,** those of restic included. The other way round works: restic can read a backup GBackup made.
- **One backup goes to one place.** For a second copy, make a second backup, or a [recovery drive](12-recovery-drive.md).
- **Cloud storage is a preview.** It is set up at the command line, and no cloud service has been tested from start to end yet. Do not let it be your only copy. See [Back up to cloud storage](04-cloud.md).

## Your computer

- **Mac:** Apple silicon only. There is no version for Macs with an Intel processor.
- **Windows:** the app is an early preview; the command line is tested further. Windows may ask before the first start.
- **Linux:** tested on Debian 13 with Xfce. The x86_64 version has not been tried on a real PC yet.
- **The .deb package does not update itself.** GBackup shows the download page when there is a new version.

## Not tested on real equipment yet

Every version restores files in automatic tests and compares them with the originals. These have not been tried on real equipment:

- restoring a whole folder on a real Linux PC (a virtual one has been tried)
- restoring a whole folder from a NAS or a USB drive and comparing every file
- pulling out a real USB drive during a restore (it has been tried with a disk image: the restore waits and carries on, or says that the files are not complete)

What has been tried on real computers, with every file compared: restoring a whole folder from Mac to Windows and from Windows to Mac.

So try it yourself: restore a folder you know, on another computer if you can, and look through it. See [Getting files back](05-restore.md).
