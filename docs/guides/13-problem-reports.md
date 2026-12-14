# Problem reports and your privacy

When something goes wrong inside GBackup, it can send a short report to the GBackup team so the fault gets fixed. The first time you open the app it asks, with two buttons: **Yes, send problem reports** or **No, don't send**. Nothing is sent before you answer, and you can change your mind at any time.

## What a report holds

- the wording of the error
- the GBackup version
- your kind of computer and system, for example "macos aarch64"

That is all. A report never holds your files, file names, folder names, paths, the name you gave a backup, or any password. GBackup removes those from the error's wording before it is sent.

Reports go only to the GBackup team. We share them with no one and never sell data. They are kept for 30 days.

GBackup sends nothing else: no usage counts, no list of what you back up, nothing about your files. Your backups go only where you point them.

## What is not reported

Things that are not a fault in GBackup are never sent: a drive that is unplugged, a storage box that is not answering, a wrong password, a full disk, a folder you have no permission to read.

The same fault is sent once an hour at most.

## See what was sent

Every report is written to GBackup's own log, word for word, as "problem report sent to the GBackup team". Open it with **Settings › Open the log**, or `gbackup logs`.

## Turn it off or on

**In the app:** Settings › Problem reports › **Send problem reports to the GBackup team**.

**From the command line:**

```
gbackup reports          # shows whether they are on
gbackup reports off
gbackup reports on
gbackup reports test     # sends one test line, so you can see it works
```

If you only ever use the command line, nothing is sent until you run `gbackup reports on`.

Setting `GBACKUP_NO_REPORTS=1` in the environment turns reports off for that program, whatever the setting says.

## Reporting something yourself

**Report a bug** in the app is separate and always there. It copies the version, your system and the recent log, then opens the support page so you can read it and paste it in. Nothing is sent until you send it.

The full policy is at gworkshop.app/privacy.
