# GBackup guides

New to backups? Start with the first guide. Each one is short and assumes no experience.

| Guide | Read it when |
|---|---|
| [Your first backup](01-first-backup.md) | You just installed GBackup |
| [Back up to an external drive](02-external-drive.md) | You have a USB or Thunderbolt drive |
| [Back up to a NAS](03-nas.md) | You have a Synology, QNAP or other network storage box |
| [Back up to cloud storage](04-cloud.md) | You want a copy outside your home or office |
| [Getting files back](05-restore.md) | You deleted or damaged something |
| [A recovery drive, and a new computer](12-recovery-drive.md) | You want to be ready for a lost or dead computer, or you are moving to a new one |
| [Fast restore](06-fast-restore.md) | You want restores without downloading |
| [Automatic backups](07-automatic.md) | You want it to run by itself |
| [Pause, stop and quit](14-pause-stop.md) | You want to hold a backup, end it, or quit while one runs |
| [What gets left out](10-filters.md) | You want to skip apps, caches, videos or your own folders |
| [How much history is kept](09-history.md) | You wonder why old versions disappear, or the backup is getting big |
| [Command line](08-command-line.md) | You script things |
| [Using GBackup with an AI assistant](11-ai-assistants.md) | You want an assistant to check, set up or restore backups with you |
| [Keeping GBackup up to date](15-updates.md) | You wonder how new versions arrive |
| [Known limits](16-known-limits.md) | You want to know what GBackup does not do, or what has not been tested yet |
| [Problem reports and your privacy](13-problem-reports.md) | You want to know what GBackup sends to its makers, and how to turn it off |

## The three things to decide

1. **What to protect.** The folders you could not re-create: documents, photos, project source code. GBackup skips files that tools rebuild on their own (dependency folders, compiler output, caches), so pointing it at a whole projects folder is fine.
2. **Where the copy lives.** Somewhere that is not the same disk. An external drive is the simplest. A NAS is better if you have one. A copy in another building or in cloud storage survives fire and theft.
3. **How often.** Daily is right for most people.

## A good setup for most people

Two backups of the same folders:

- one to a drive or NAS at home, for quick restores
- one somewhere else, in case the home copy is lost with the computer

One backup is far better than none. Start with one and add the second later.

## What GBackup does to your files

- Your original files are only ever read, never changed.
- The backup is encrypted. Nobody can read it without the recovery password.
- It keeps history: each run is a point in time you can go back to.
- It stores backups in the restic format, an open format. If GBackup ever disappeared, the free `restic` tool can still read your backup with the same password.
