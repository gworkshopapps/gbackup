# Pause, stop and quit

A backup can be paused, stopped or left half way at any time. Nothing already sent is lost: the next run picks up from where this one ended.

## The buttons

While a backup, a check or a restore runs, its page shows **Pause** and **Stop** beside the progress bar.

| Button | What it does |
|---|---|
| Pause | Holds the work where it is. Press **Resume** to carry on. Useful when you need the network or the drive for something else. |
| Stop | Ends this run. The page says "Stopped" straight away. |
| Back Up Now | Starts a run. |

The same three are in the list of backups on the left, as small icons on each row, so you do not need to open a backup to pause or start it.

## From the menu bar or tray icon

Click the GBackup icon in the menu bar (Mac) or system tray (Windows and Linux). While a backup runs, the menu shows which backup it is, how far along it is, how much is done, the speed and the time left, with **Pause**, **Resume** and **Stop** right there. When nothing is running it shows when each backup last succeeded.

## From the menus

The **File** menu has **Back Up Now**, **Pause or resume** and **Stop**, along with **New backup…**, **Open an existing backup…** and **Settings…**. **View** opens the log, and **Help** has the guides, Report a bug and Check for updates. On a Mac the menus are at the top of the screen, with the usual keys:

| Key | Does |
|---|---|
| Command-N | New backup |
| Command-O | Open an existing backup |
| Command-B | Back up now |
| Command-comma | Settings |

On Windows and Linux the menus are at the top of the GBackup window.

## After you press Stop

A backup you stopped stays stopped. Its automatic schedule waits, and under its name you see "Stopped by you. Automatic backups start again once you press Back Up Now." This holds even if you quit and reopen GBackup.

Over a slow network link, Stop can take a moment to let go of the destination. The page says so while it does; you do not need to wait for it.

## Quitting during a backup

Closing the window does not quit GBackup: it stays in the menu bar or tray and keeps working. **Quit GBackup** during a backup asks once, then quits. The backup carries on the next time GBackup opens.

## Renaming

A backup cannot be renamed while it is running. Rename it when the run has ended.
