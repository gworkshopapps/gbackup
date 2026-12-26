# Fast restore

Normally a restore fetches your files from the backup destination. Over the internet that can take hours.

**Fast restore keeps a second copy of the backup on this computer** (or on a drive attached to it). Restores then read from that copy: no download, and they work with no connection at all. When the destination is not connected, the page lists the points in time of the local copy.

## The trade

It uses disk space. GBackup tells you how much before you turn it on.

When setting up a backup, on the page **How often**, tick "Also keep a copy on this computer", choose a folder, and press **Check space**. You will see:

- how much it will use at most
- how much is free now
- how much will be free afterwards

If it does not fit, GBackup says so instead of filling your disk. The copy is compressed, so it is usually smaller than the figure shown, and it grows slowly as history builds up.

From the command line:

```sh
gbackup fast-restore preview documents ~/GBackup-fast-restore
gbackup fast-restore enable  documents ~/GBackup-fast-restore
```

## Afterwards

The backup's details always show how much space the local copy is using and how much is still free.

To get the space back:

```sh
gbackup fast-restore disable documents --delete
```

Your main backup at the destination is not affected.

## It is not a second backup

The local copy lives on the same computer as your files. It makes restores quick; it does not protect you if the computer is lost. The copy at the destination does that.
