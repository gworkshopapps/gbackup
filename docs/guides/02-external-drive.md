# Back up to an external drive

The simplest reliable setup.

## What you need

A USB or Thunderbolt drive with more free space than the folders you are protecting. Twice as much is comfortable, because the backup keeps history.

## Steps

1. Plug the drive in.
2. In GBackup press **New backup** and choose your folders. On the page **Where to keep it**, pick the drive from the list. If it is missing, press **Look again**.
3. Press **Create backup**, save the recovery password, then press **I saved it. Start the first backup**.

## Living with it

- **Leave it plugged in** and set the backup to automatic. That is the least effort.
- **Or plug it in now and then.** With automatic backups on, GBackup notices the drive and starts by itself. While the drive is away it simply waits: it shows one quiet line saying so and does not nag.
- It is fine to unplug the drive mid-backup if you have to. The next run picks up where it stopped. Eject it properly when you can.

## One drive is one copy

If the drive sits next to the computer, a fire or burglary takes both. When you can, add a second backup somewhere else: a drive kept at the office, a NAS at a relative's house, or [cloud storage](04-cloud.md).
