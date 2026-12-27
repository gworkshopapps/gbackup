# Automatic backups

A backup you have to remember is a backup that stops happening.

## Turn it on

Select the backup, and in its details set **Automatic** to one of:

- Every hour
- Every 6 or 12 hours
- Every day, at a time you choose. Type it in the box beside the list ("1:30 PM" or "13:30"), or pick a half hour from the arrow next to it

New backups made in the app start as "every day at 12:00 PM".

## Start GBackup when you log in

Automatic backups run while GBackup is open. To have it open by itself, tick **Start GBackup when I log in**: in the walkthrough, on the page of a scheduled backup that says it does not run after a restart, or at any time in Settings. It then starts quietly each time you log in: no window, only its icon in the menu bar (Mac) or the system tray (Windows and Linux). Click the icon and choose **Open GBackup** when you want the window.

**Quitting stops them.** When you quit GBackup while backups are scheduled, it names them and asks first. **Keep running** closes the window and leaves GBackup at work behind its icon.

At a terminal: `gbackup autostart on`, `gbackup autostart off`, or just `gbackup autostart` to see which it is.

## The weekly check

Once a week, after a backup, GBackup checks each backup that has a schedule: it looks whether everything is there, and reads a part of it back, picked at random. It takes a few minutes and shows as one line on the backup's page; a backup you start meanwhile goes first. It does this only while the computer is plugged in. If it finds damage, the backup's page turns red and stays red until a full **Verify** passes. Pieces that are missing are sent again by the next backup, as long as the files are still on this computer, so run a backup first and then press **Verify**. If it is still red, keep your files and make a new backup in a new folder. If the check could not be made, the page says so, and GBackup tries again later.

The switch is in **Settings**, under **Automatic backups**: **Check the backup by itself**. The **Verify** button is the thorough one: it reads every stored byte.

## If backups stop without you noticing

GBackup can have your computer check once a day that backups still happen. It takes a moment and opens no window. If a scheduled backup is more than 3 days old, you get a notification, even while GBackup is closed. GBackup asks you about this once. The switch is in **Settings**, under **Automatic backups**, and at a terminal: `gbackup daily-check on`, `gbackup daily-check off`.

When you remove GBackup, the check stops with it. What is left of it goes away by itself: on Linux the next time it would run, on Windows the uninstaller takes it along, and after deleting an unzipped copy it ends within 30 days. On a Mac nothing can start any more, though macOS may keep it in its list for a while. To remove it at once on any system, turn the switch off before you remove GBackup.

If your desktop has no system tray, GBackup opens its window instead, so it is never running out of sight with no way to reach it.

## Keep GBackup running

Closing the window does not quit GBackup. It stays in the menu bar (Mac) or system tray (Windows and Linux) and runs backups on schedule. Use **Quit GBackup** from that icon to stop it completely. The icon's menu also shows how a running backup is getting on, with Pause and Stop.

If you would rather not see the icon, untick "Show in the menu bar" in **Settings**. Open the app again when you want the window back. On a Mac, clicking the Dock icon does it too.

## When it cannot run

GBackup does not interrupt you about things that will sort themselves out. It shows one quiet line under the backup's name and tries again by itself:

| You see | What it means |
|---|---|
| Waiting for the backup destination to be connected | The drive is unplugged or the network share is not connected. It starts as soon as it is. |
| Stopped by you | You pressed Stop on this backup. It starts again once you press **Back Up Now**. See [Pause, stop and quit](14-pause-stop.md). |
| Holding off while the battery is low | On battery below 30%. It starts when you plug in. You can turn this off in **Settings**. |

A computer that goes to sleep pauses its backup, which carries on when it wakes. To keep it awake, turn on **Keep the computer awake during a backup** in **Settings**. It is off at first, and works only while a backup runs and the computer is plugged in. Closing the lid of a laptop still puts it to sleep.

After a failed attempt it waits 15 minutes before trying again. A backup that was cut off, because GBackup was closed or the computer shut down, carries on within a minute of GBackup opening again.

On a Mac, a backup that needs Full Disk Access asks for it before it starts. If nobody answers within ten minutes, it runs without the locked folders and shows them as **Skipped**. Press **Back up without them** and scheduled backups stop asking.

## When it does want your attention

The status dot turns amber or red only when something is actually wrong:

- **Backup is getting old**: no successful backup for three days
- **Needs attention**: the last attempt failed
- **The backup has a problem**: a check found stored data damaged or missing. Press **Back Up Now**, then **Verify**. See [What the colors mean](01-first-backup.md#what-the-colors-mean)

## Being told when something is wrong

With "Tell me when a backup fails" ticked in **Settings**, GBackup shows a system notification when an automatic backup fails, and once a day at most when a scheduled backup has not succeeded for more than three days. It stays silent about things that fix themselves, such as an unplugged drive.

## Without the app

On a server, or if you prefer the system scheduler, run this from cron or Task Scheduler every 15 minutes:

```sh
gbackup run-due
```

It runs whatever is due and skips quietly when a destination is not connected.
