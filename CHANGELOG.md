# Changelog

## 0.7.31

- **A backup folder that cannot be read for a moment is no longer taken for an empty one.** When a network drive stumbled at just the moment the weekly clean-up looked at the backup, the clean-up could throw away the data of every point in time, and the page still said "protected". Now GBackup stops with a message and changes nothing. As a second safeguard, a clean-up also stops when it does not see the newest point in time, or when it would clear out everything; the backup's page says so.
- **A recovery drive is checked before it is called ready.** Pieces that were lost or cut off on it are copied again. Before, an updated drive could be called ready although its files could not be restored.

## 0.7.30

- **Verify reads the whole backup from its drive.** The small files that hold a backup together (the lists of its pieces, its points in time, its key) were compared with copies on your computer. Damage of just those on the drive went unnoticed there, though another computer could not open the backup. Verify and the weekly check find it now, and say what it is.
- **One damaged file no longer closes the whole backup.** Everything else can be listed, browsed and restored, on a new computer too. GBackup works around the damage in memory and writes nothing to the backup for it, so this also works from a drive that is full or can only be read. The page turns red and stays red.
- GBackup does not repair such damage. When the page is still red after **Back Up Now** and **Verify**, make a new backup in a new folder and keep the old one: what is not damaged can still be restored from it.
- **A sign-in no longer gets into the log.** With a storage server's address that holds the name and password (`rest:http://name:password@…`), a password with a quotation mark or a slash in it stayed in the log on your computer. Logs already kept are cleaned once at the next start. Problem reports never held it.
- **Your own folders called Pods, venv or DerivedData are backed up.** With "Developer build files" left out, such a folder was skipped with everything in it, whoever had made it. Now only what the developer tools put there is left out. The next backup takes in what was missing.
- **A renamed backup keeps its points in time to itself.** A new backup that was given the old name, in the same folder, shared them: each clean-up thinned out both, and a restore could bring back the other one's files. It is refused now, and two that already share are no longer thinned out.
- **A restore no longer leaves out a file that the fast-restore copy missed.** When a file could not be read while that copy was made, the copy counts as not updated now, and the file comes from the destination.
- **Damage found while a clean-up is running stays on show.** The page could go back to green.
- **Two drives in turn in the same place:** when one was swapped for the other in the middle of a backup, the rest went into the backup on the second drive, which could not be opened after that. Not one piece is written there now unless GBackup has opened that backup too and starts anew on it.
- **A backup dated in the future by a wrong clock** no longer pushes today's out.

## 0.7.29

- **Nothing of yours is taken for clutter by its name.** The filters for temporary files and unfinished downloads leave out files only (and Safari's own unfinished downloads, which are folders). Before, a whole folder called `Novel.part` or `Scans.tmp` was left out with everything in it. On a Mac, only programs in `Applications/Utilities` are left out now, not other files there. The next backup takes in what was missing.
- **Leaving out a folder whose name ends in a space** left out the folder of the same name without the space instead.
- **The fast-restore copy asks for far less room.** It counted files that are left out and the empty parts of large files, and stopped being updated on a full disk even when hardly anything was new. A copy that has already stopped may need some room made once.
- **Problem reports: a folder's name with an apostrophe or a colon in it stays out completely.** Before, some words of such a name could get into a report.

## 0.7.28

- **A new backup could vanish from the list.** When two GBackup programs saved the settings in the same moment, one of them wrote over the other. Now each writes down only what it changed. Backups already made were not affected.
- **A drive that goes away can no longer make a false "done".** Where a drive or share leaves an empty folder behind (`/mnt/nas` on Linux), the rest of a backup went onto the computer's own disk and was called finished.
- **An address is no longer taken for a folder.** Typed as the place for a backup, `smb://nas/Backups` became a folder of that name on the computer's own disk. It is refused now, and so is part of a path, such as `nas/Backups`, and a backup you already have at such an address turns red and says what to do.
- **Restoring over a folder never reaches out of it.** A folder or file there that was a link to somewhere else was written through. When a restore fails, whatever it had moved out of the way is put back.
- **Mac: old fonts, custom icons and other files with a "resource fork" come back whole,** also when they are read-only. The next backup puts it right for the files that are still there.
- **Known limit:** two backups or two computers in one folder: give each its own folder, until a later version says that sharing is safe. In rare cases the newest point in time may not restore. To check, press **Verify** once.

## 0.7.27

- **The Mac icon has the same size as the others in the Dock.** It was a little too big. The drawing is the same.
- **Windows: notifications come from GBackup**, with its name and icon. They said "Windows PowerShell" before.
- Linux: notifications carry GBackup's icon, and on Wayland desktops the window is matched to its menu entry, so the right icon is shown.

## 0.7.26

Every screen looked over, in the smallest window and in several languages.

- **The icons in the list on the left are level:** the dot, start, rename and remove all sit in the middle of the row.
- **The file list fits the window.** In a small window the dates ran off the right edge. Each file now has two lines, its name and then its size and date, with the buttons at the right.
- **The view of a running backup fits too.** In a small window it was wider than the page, and "Running for" was broken in two.
- The backup's page is easier to read: every label stands beside the first line of what it names, long paths use the whole width, and the small buttons are no longer squashed flat.
- Large words are never broken in the middle, in any language. Outside English, times are shown as 18:00 everywhere.
- **"Last try failed" under Backup checked no longer alarms without a reason.** It says that the newest check did not finish, and why when you point at it. It turns yellow only when the last good check is more than two weeks old.
- When only files of the system were skipped, the top says "all your own files are backed up" instead of "everything".
- When an action in the window and a running job were saved in the same instant, one of the two could be lost. Fixed.
- Setting up: chosen folders show their own name first, and the first button is in view in a small window.

## 0.7.25

- **Three things at a glance, at the top of every backup's page:** whether the last backup worked, when it was, and when the next one is. Each in large letters, with how long and the time: "Worked", "11 h ago, yesterday 8:10 PM", "in 9 h, today 6:00 PM". When the last one failed, was stopped or was cut off, it says that, with how old the last good one is.
- The icon's menu says the same three things for each backup, and the list on the left shows how long ago the last one was.

## 0.7.24

- **Quitting warns you when backups are scheduled.** They run only while GBackup is running. Now it names them and asks first: **Keep running** closes the window and goes on quietly behind the icon, **Quit and stop the backups** really quits. On a Mac this also holds for Quit in the Dock's menu. Logging out, restarting and shutting down are never held up.
- **Starting by itself after a restart is offered where it matters.** The walkthrough has **Start GBackup when I log in**, ticked, on the page about how often to back up. A scheduled backup on a computer where GBackup does not start by itself says so on its page, with a button that turns it on.
- When the app was moved to another folder, starting at login follows it. Before, it silently stopped.
- When something is running and you quit, **Keep running** is now the button that stands out.

## 0.7.23

- **A false "The backup has a problem" clears itself.** Before 0.7.19, a Verify that lost its connection, for example because the laptop went to sleep, noted every piece it could not read as damage. That note stayed, red, through later versions and later backups. GBackup now sees that nothing but a lost connection is behind it, and the weekly check looks again by itself. Real damage stays red.
- **The two steps on that card tick off as they should.** For a problem found by an older version, step 1 stayed open however often you backed up. The card also says when the problem was found.

## 0.7.22

A second full review, with the everyday actions done one by one in the app. Those are now automatic tests on every system.

**Your files**

- **Leaving out one folder leaves out only that one.** A chosen folder with a comma or brackets in its name, such as `Smith, John` or `Photos [2019]`, was read as several rules or as a pattern: other folders were left out instead. If you chose such a folder, look at **Left out** on the backup's page and choose it again.
- **A backup that suddenly holds far fewer files is no longer shown as green.** An emptied folder or a drive that was not there used to end in "Your files are safe". Now the page says what happened, and nothing older is removed until it is settled.
- **Old points in time are thinned out again.** One file that was skipped every time kept the clean-up from ever running, so the backup kept growing. If that was so for you, the next backup removes what your history rule says.
- **Command line:** `restore --overwrite` replaces a link that lies where a file goes. It used to write through it, into the file the link points to.
- **Windows:** a backup kept inside a folder it protects no longer backs itself up.

**Saying what is so**

- A failed automatic backup, or damage found by the weekly check, is told by a notification also while the window is closed.
- `gbackup status` and AI assistants no longer say "protected" when a check found damage or files were skipped.
- Only reading everything back counts as "verified".
- A full drive, a folder that is gone and a drive that is not connected are said in plain words, with what to do.

**In the app**

- **Take a folder out of a backup:** Remove, beside each folder.
- When the destination is not connected, the points in time of the fast-restore copy are listed, to browse and restore.
- All points in time can be reached, not only the newest 50, and on a network drive the list shows as soon as it is read.
- When the keychain has lost the recovery password, the page asks for it.
- Browsing works while a backup is paused. Deleting a backup with its files shows as a job. Connecting to a backup and removing one no longer hold up the window.
- In a small window nothing lies over anything else any more, unticked boxes can be seen, and Escape answers "Are you sure?" with no.
- A half-filled walkthrough is kept when you look at something else. **Check for updates** shows its answer. On Windows, the path in the file browser leads up folder by folder.

**Command line and assistants**

- A backup cannot be given a name that differs from another only in upper and lower case. A refused rename no longer moves the other backup's password.
- An AI assistant cannot choose a history rule that keeps less, and a rule that would leave out everything, or that cannot be read, is refused everywhere.
- Problem reports no longer hold a single name in backticks, and storage sign-ins are not printed.
- `plan folders --remove`, `plan filter --on/--off build-files`. A typing mistake ends with 1; 2 is only for a check that found a problem.

## 0.7.21

- **An update download that breaks off is tried again by itself**, up to three times. Before, a slow moment at the server ended the update with a message and you had to press again.
- **Windows: the daily check comes back after a long time away.** When the computer was off for a month, the daily check ended by itself and stayed away, although Settings still showed it switched on. A daily check you removed yourself still stays away.

## 0.7.20

- **Add a folder to a backup you already have.** On the backup's page, **Add another folder** is under the list of folders. The folder is in the backup from the next one on, and older points in time stay as they are. A folder that is already protected, or lies inside one that is, is not added twice. At the command line: `gbackup plan folders <name> --add <folder>`.
- **Browse files:** Restore and Versions now come straight after the file name, so a narrow window cuts off the date, never a button.
- **A settings file that cannot be read is said to be so.** GBackup used to open as if it were newly installed, with no backups and no message, and connecting to a backup then wrote over the file. Now it names the file and what is wrong with it, and changes nothing until that is put right. Backups and passwords were never touched by this.
- **Connecting to a backup that already exists** now says that automatic backup is off for it, and where to switch it on. Before, the walkthrough asked for a schedule and then dropped the answer without a word.
- A restore or a check that you stop no longer says "the next backup picks up from here". A stopped restore says that the files in that folder are not complete.

## 0.7.19

From a review of every part of GBackup for faults that could stand in the way of version 1.0. Each fix below has a test of its own.

- **A check that loses its connection no longer calls the backup damaged.** When the drive or the network went away during Verify or the weekly check (a laptop that fell asleep is enough), every piece that could not be reached was reported as "damaged or missing" and the page turned red, although nothing was wrong. Now GBackup waits for the destination, reads those pieces again and compares each with its checksum. Only what is then wrong or gone is a problem. If the destination stays away, the check says that it could not finish. Is your backup red after a Verify that was cut short? Press Verify again with the computer awake and connected.
- **A restore carries on when the backup comes back.** If the backup's drive or the connection went away in the middle of a restore, the restore ended with a long technical message and left files that had the right size but were not complete. Now it waits for the destination and carries on by itself, and checks what is already there. If it still cannot finish, it says plainly that the files in that folder are not complete.
- **After Stop, the list of points in time loads again.** Until the next backup started it could show "Reading the backup…" for ever, the file browser too, and removing a backup with its files could do nothing without saying so.
- **The red card shows the way out in two steps**, each with its own button: back up again, then Verify. The first is ticked off once it is done.
- **Verify shows what it is doing.** It first looks whether everything is there, which has no percentage and can take a while on a network drive, and says so. The percentage is for reading everything back. Before, it ran to 99% in seconds and then only said "working".
- **Points in time you can restore:** the buttons no longer lie over the text.
- **Browse files: one long file name no longer hides the Restore button.** A long name pushed the size, the date and the Restore and Versions buttons of every row in that folder out of the window. Long names are now cut short, and shown in full when the pointer rests on them.
- **Updates are put in place more safely.** The whole new version is copied beside the old one before the two change places, so a power cut during an update no longer leaves a broken program.
- **A first backup that never finished is reported as overdue**, like any other that is more than 3 days old.
- **Keep the computer awake** now also holds during Verify and during a restore.
- Renaming a backup while the keychain is locked is refused, instead of leaving the password under the old name.
- A drive that is too small is named with sizes in GB, not as a long row of digits.
- During Verify or a restore, GBackup no longer shows how much the backup before had sent.

## 0.7.18

- **Restoring a Mac or Linux backup on Windows:** files whose names Windows doesn't allow now come back with a similar name. Before, the restore could stop or leave them out. A file named `Re: offer.txt` even came back looking empty, while GBackup reported success. It now becomes `Re_ offer.txt`, and GBackup says how many names had to change.
- **Restoring on Linux or to a USB stick:** a name that is too long there, or has characters the drive does not allow, no longer stops the restore. It is changed in the same way.
- **Two files whose names look the same are both restored.** The same accent can be stored in two ways. On a Mac, two such files in one folder became one, and GBackup reported success although one was lost. Now the second one gets a number. This is rare, and can only happen with a backup made on Linux or Windows.
- **Restored a backup on another system before?** The backups themselves were always complete. If you restored a Mac backup on Windows or Linux, or a Linux or Windows backup on a Mac, restore it again with this version, into a new folder.
- **Windows says it before a restore:** restored files get the permissions of the folder you put them in. A file only you could open may then be open to others who use the computer.
- **Links left out on Windows are counted.** GBackup cannot restore links to other files (symbolic links) there. It now always says how many were left out.
- **When a check has found a problem**, the red card now says what helps: press Back Up Now, then Verify.

## 0.7.17

A safety release, from a new review of the code that backs up, restores and deletes. Every fault below was tried on test folders first, and each fix has a test of its own.

- **A backup repairs itself when stored pieces are missing.** When a check had found that something was gone from the destination, the page turned red, but later backups still ended as done without sending it again, and restoring those files failed. Now the next backup sends the missing pieces again, as long as the files are still on this computer. The page stays red until **Verify** has read everything back. Is your backup red now? Run a backup, then press Verify. Pieces that are there but damaged are found and shown, but not repaired: keep your files, and make a new backup in a new folder.
- **Switching off a fast-restore copy can no longer delete a backup.** At the command line, a fast-restore copy could be given the folder a backup is kept in. `gbackup fast-restore disable --delete` then deleted that whole backup. Such a folder is now refused, and a copy that was already set up that way is not deleted.
- **Another computer's backup is not deleted with yours.** When two computers kept a backup of the same name in one folder, "Also delete the backed-up files" could take both. GBackup now leaves the folder alone if it holds points in time of another computer, or if it cannot look because the password is not there.
- **All versions of a file are listed.** With a fast-restore copy that was switched on later, the Versions list showed only what that copy held. Older versions were still in the backup, but not on the list.
- **`restore --overwrite` replaces damaged files.** A file with the right size and date was taken to be fine without a look. It is now read, and put right if it differs.
- **What a check finds during a backup is remembered.** A backup that ended after the check could wipe the finding.
- At the command line, a destination given as a relative path is kept as a full path.
- **The Windows files are signed**, by Fill in the Blank, LLC. Windows may still ask before the first start, until enough people have used the signed version.

## 0.7.16

- **A setup program for Windows.** `GBackup-0.7.16-Windows-setup.exe` installs GBackup for your user, with no administrator rights: Start menu entry, desktop shortcut if you want one, and an uninstaller under Installed apps. Run it over an unzipped copy and everything goes on as before: scheduled backups, starting at login, the daily check, settings and saved passwords. Uninstalling removes the program only. The `.zip` stays, as the portable version, and both update themselves.
- **Restart to update works on Windows.** The button installed the update, but then an error box came up instead of the new GBackup. Coming from 0.7.15 or older you may see that box once more: close it and open GBackup yourself, the update is in place.
- **GBackup has its icon on Windows**, in the taskbar, in File Explorer and on shortcuts.

## 0.7.15

- **The home network when you are home (Mac).** A share that is still connected over a VPN such as Tailscale is now reached by its home address for the length of a backup, check or restore, when GBackup knows both addresses. Your own connection stays as it is, and GBackup falls back to it when the home address does not work. There is no password to save for it. A new **Check** button beside each address says whether it works.

## 0.7.14

- **A daily check on your backups.** Your computer's own timer starts GBackup for a moment once a day. If a scheduled backup is more than 3 days old, it tells you, even when GBackup is closed or its window will not open. GBackup asks you first, and there is a switch in Settings. At a terminal: `gbackup daily-check on` or `off`.
- **Signed updates on every system.** GBackup installs an update only when the release carries our own signature, on Windows and Linux too.
- **No more question about reopening windows.** After GBackup had stopped unexpectedly, macOS could ask each time whether to "reopen its windows". It has none to reopen, so macOS no longer asks.
- **The good news first.** When a backup is done, a green card says so, with how many files are safe. Locked files of the system itself no longer turn the backup's status yellow; a skipped file of your own still does, and the card always says how many were skipped.
- **Backups are checked by themselves.** Once a week, after a scheduled backup, GBackup looks whether everything is there and reads a part of it back. Only while the computer is plugged in, and damage it finds stays on the page in red. There is a switch in Settings; the Verify button still reads every byte.
- **Clearer buttons.** Start, pause and stop are solid signs, the open backup in the list has one solid colour, and in a narrow window the buttons no longer lie over the text. Skipped items stand on a line of their own, with a real **See why** button.
- **100% means finished.** The last files could still be on their way while GBackup already said 100% and "about 0s" left. It now says "Sending the last files", with how fast they arrive and how long that takes, and 100% only when all is done.
- **An urgent update also says so in a box**, once each time GBackup opens. Any other update only shows as the button above Settings.

## 0.7.13

- **GBackup opens again when a backup is overdue.** On a Mac whose last backup is more than 3 days old, version 0.7.12 and older can close right after opening. Backups stop too. Download 0.7.13 by hand from [gbackupapp.com](https://gbackupapp.com) and put it in place of the old one; your backups and settings stay as they are.
- **No more "Choose Application" window.** On a Mac, GBackup's first notification could bring up a window asking "Where is use_default?". It is gone.
- **Updates no longer pop up.** A new version shows as a button beside Donate, above Settings. One press downloads it, installs it and opens GBackup again.
- **Keep the computer awake during a backup.** A new switch in Settings, off at first. It works only while a backup runs and the computer is plugged in. Closing the lid of a laptop still puts it to sleep.
- **An earlier backup's password is never written over.** Making a new backup with the name of one you removed replaced the old one's saved recovery password. It is now kept in the keychain under its own name. If this happened to you before 0.7.13, the old password is no longer on the computer: keep the copy you wrote down, it still opens the old backup.
- **Deleting a backup's files spares other backups in the same folder.** If another backup is kept there too, also one from another computer, nothing is deleted.
- **A damaged fast-restore copy no longer stops a restore.** GBackup now takes the files from the destination, as it was meant to.
- **A restore that does not fit says so** before it fills the drive, instead of ending with an internal fault.
- **Restoring to USB sticks and other simple drives works for more files.** Files with several names (hard links) stopped the restore on drives without them. Files whose names differ only in capital letters became one file; now both are kept.
- **An interrupted backup is still picked up** when one of its folders was missing in between.
- **Security fixes** in the updater.

## 0.7.12

- **A slow network share is seen to move.** On a slow line, what has reached the destination now counts up while each piece is being sent, instead of standing still for minutes at a time.
- **`gbackup status` answers at once**, even while a backup runs over a slow share. It no longer adds up the size of every file in the backup.
- **Backups to more storage boxes work.** Some shares (Samba without Apple's extensions) refused the Mac's way of making a file safe on disk, and the backup failed. GBackup now falls back to the share's own.
- **Connecting a share never hangs.** When macOS asks a question on screen while GBackup reconnects a share, GBackup stops waiting after 40 seconds.
- **Locked crash-report files are left out.** Browsers' and apps' Crashpad folders and File Provider's tombstones can only be read by their own program, so they only ever showed up as "Skipped". The log names unreadable items a few times per backup, not hundreds.

## 0.7.11

- **The steps fit the window.** When setting up a backup, the row of steps at the top ran off the right edge on Linux. It now continues on a second line when it needs to.
- **"I already have a backup" finds it from the drive.** Choosing the drive or the GBackup folder on it is now enough. Before, only a recovery drive or the backup's own folder was recognised. When several backups are there, GBackup says so. The same goes for `gbackup connect`.

## 0.7.10

- **Asks for the access it needs, first.** On a Mac, setting up a backup now starts with Full Disk Access, and a backup that needs it asks before it starts. One button opens System Settings, and a small helper stands beside it: which row to click, and GBackup's own icon to drag into the list. The backup carries on by itself once GBackup is reopened.
- **See what was skipped.** When a backup could not read everything, its page shows a "Skipped" figure. Press it to see what and why, by name (Photos, Mail, other apps), with the button that puts it right. This takes the place of the line of warning text.
- **Folders you may not read are named when you choose them**, on macOS, Windows and Linux, not after the backup has skipped them.
- **Full Disk Access is recognised on macOS 27.** GBackup used to say it was off there even when it was on.

## 0.7.9

- **The Dock icon brings the window back.** On a Mac, closing the window keeps GBackup running in the menu bar. Clicking its Dock icon now opens the window again.
- **Open the log.** A button on a running backup opens the full log as a text file. Pause, resume, the computer going to sleep and any stretch with no headway are written there.

- **Permission questions come first.** On a Mac, GBackup now touches the folders macOS asks about (Desktop, Documents, Downloads, iCloud Drive and others) at the very start of a backup, so the questions appear at once, not hours in while nobody is looking. A backup's page also says when macOS is holding folders back, with a button to give GBackup full access.

- **Updates are hard to miss.** When a newer version is out, GBackup says so by itself once each time it opens, with the update button right there. The button also stays in the side column until you update.
- **Much faster to network shares.** Backups to a NAS or other share are written in large pieces: about 20 times faster on the share it was measured on.
- **Carries on at once.** A backup cut off by closing GBackup resumes within a minute of opening it again, not after 15.

- **Roomier dialogs.** Every dialog (quit while a backup runs, rename, remove, add an address, problem reports) has more space around its text and buttons.

- **Whole path on rollover.** File lines during a backup show the start of the path and the file's name; rest the pointer on one to see the whole path.
- **Smoother progress ring.** The ring's edges are no longer jagged.

- **A slow destination no longer looks stuck.** While a backup runs, GBackup shows how much is being sent to the destination right now, for how long, and how much has arrived in this run.

- **The wait counts down.** When a connection problem makes GBackup wait before trying again, the seconds now count down on screen, and the line shows in your language.

- **Room on the destination.** Each backup's page now says how much the backup takes on its destination, how much is free there, and what is still to come: for a first backup or one running now, how much is left to send and how much will be free afterwards; later, how much a backup usually adds. It turns red when what is still to come will not fit. The walkthrough shows the same when you choose where the backup goes: how much your folders hold and how much is free there. Also in `gbackup status` (and `--json`) and for AI assistants. Cloud storage does not say how much is free, so only the sizes are shown there.
- **The window opens at once.** GBackup used to look at the backup's network drive before drawing its window, so away from home, or with a slow storage box, the window took seconds to appear and stalled briefly every 20 seconds. That look now happens in the background (measured with a drive that does not answer: 3.3 seconds before, 0.15 after). The log notes how long the window took to open.

## 0.7.8

- **GBackup updates itself.** When a newer version is out, GBackup downloads it, checks it against the release's list of checksums (and on macOS that it is signed by the same developer), and puts it in place in the background. The button in the side column then reads "Restart to update"; otherwise the new version is simply used the next time GBackup opens. It looks when it opens and every six hours while it stays open. Settings > Updates has the switch "Install updates by themselves"; with it off, one press on "Update to version…" does the same. A copy installed from the .deb is left to the system's installer and gets the download page. From the command line: `gbackup update`, or `gbackup update --check`.
- **Quitting during a backup works.** GBackup asks once, then quits. Nothing already sent is lost, and the backup carries on the next time GBackup opens.
- **The icon's menu shows what is going on.** While a backup runs, the menu under the menu bar or tray icon shows which backup, how far along it is, how much is done, the speed and the time left, with Pause, Resume and Stop right there. When nothing runs it shows when each backup last succeeded.
- **A tidier side column.** Settings sits at the very bottom. Report a bug and Donate are smaller and side by side above it, Donate in the same orange as the other GWorkshop apps, with an x to put it away (it stays in the Help menu).

## 0.7.7

- **A menu bar: File, Edit, View and Help.** New backup, open an existing backup, Back Up Now, Pause or resume, Stop, Settings, the log, the guides and the rest are now in the menus, with the usual keys on macOS (Command-N, Command-O, Command-B, Command-comma). On Windows and Linux the bar sits at the top of the window.
- A backup you stopped now stays stopped after GBackup is closed and reopened, until you press Back Up Now.
- On macOS the GBackup mark in the menu bar is a little smaller, to match its neighbours.
- **Stop answers at once.** On a slow or dropped connection the engine can take a while to let go of what it was writing, and 0.7.6 showed nothing but a job that looked stuck. The backup now says Stopped straight away, tells you it is letting go of the destination, and no longer keeps you from quitting.

## 0.7.6

- **Pause, Resume and Stop.** A running backup can now be paused and carried on from the same place, or stopped outright. The buttons sit at the top of the backup's page, where Back Up Now is, and beside each backup in the list, so they are one click away from anywhere in the app. Stopping loses nothing that was already sent: the next backup picks up from there. A backup you stopped is left alone by the schedule until you press Back Up Now. Verifying and restoring can be paused and stopped the same way.
- **Start from the list.** Each backup in the list has its own start button.
- On macOS the percentage in the menu bar is smaller, in even-width digits, so it sits quietly beside the clock.
- Renaming a backup while it runs now says plainly that it can be renamed once the run has finished or been stopped.
- Inside: the app's code is now split into parts (theme, widgets, job controls, one file per screen) so new features reuse what is there.

## 0.7.5

An important fix for 0.7.3 on macOS. Please update. (0.7.4 was not released.)
- A network share that is connected but slow to answer (a storage box busy with a large backup) could be taken for a dropped one, and 0.7.3 then disconnected it to connect it afresh, cutting off the backup that was writing to it. No backed-up data was harmed, and the backup carries on from where it stopped, but it should never have happened. A connected share is now never touched while it still answers, however slowly: only a connection that has itself gone silent, to a machine that no longer answers, is cleared away.
- The cause on many Macs: macOS did not let GBackup reach devices on the local network, and never asked, so a healthy storage box at home looked as if it had gone. GBackup now asks for that permission. If you said no, turn it on under System Settings > Privacy & Security > Local Network.
- While a backup is running, nothing else tries to reconnect its share.
- A second connection that lands beside the first (shown as "Backups-1" in Finder) is taken away again.

## 0.7.3

For laptops that come and go:
- A backup that loses its destination part-way (the laptop left the network, the drive was unplugged) now waits for it, reconnects the share by itself and carries on. If it stays away, the backup steps aside and starts again the moment the destination is back, instead of waiting a quarter of an hour.
- A network share can be known by several addresses, for example the storage box at home and the same box over a VPN such as Tailscale. GBackup notes each address the first time the share is connected that way, tries each one that answers when the share drops, and prefers the home network. See them on the backup's page under "Network addresses", or with `gbackup plan share <name>`.
- A connection left hanging by a network that is no longer there is cleared away before reconnecting, and no longer freezes the window while GBackup looks at it.
- "Already being worked on" is no longer sent as a problem report.

## 0.7.2

- The time of a daily backup can be typed: "1:30 PM", "13:30", "9" and similar all work. The list beside it offers every half hour. Before, only whole hours could be chosen.

## 0.7.1

Managing your backups in the app:
- Rename a backup whenever you like: the pencil next to its name, or a right-click. Everything it has backed up stays with it, and so does its recovery password. On the command line: `gbackup plan rename <name> <new-name>`.
- Remove a backup from the app: the bin next to its name, a right-click, or the button on its page. GBackup asks "Are you sure?" first.
- When removing, you can also choose to delete the backed-up files. The dialog shows the exact folder that will be deleted and how many points in time it holds, in red, and the button says what it will do. Left unticked, the files stay and the backup can be connected again later. Your own files are never touched.
- GBackup looks for a new version when it opens and shows an "Update to version…" button when there is one. It asks GitHub for the latest version number and sends nothing about you or your backups. Switch it off in Settings, under Updates.

Fixes:
- The list of points in time no longer runs past the right edge of its card.
- When a backup is already being run by another GBackup window or the command line, the app waits quietly instead of trying again every 20 seconds and filling the log with failures.

## 0.7.0

A safety release, from a full review of the code by three independent reviewers.

Protecting your backups:
- Only one program can work on a backup at a time. The app, the command line, a scheduled command and an assistant can no longer run the same backup together.
- A backup that could not read some files now says so, on the backup's page and in the result, instead of showing a plain success. If nothing could be read, it is a failure.
- After a backup that skipped files, or that suddenly holds far fewer files than the last one (an unplugged disk, an emptied folder), no older points in time are removed.
- History is thinned for each computer separately, so two computers sharing a backup cannot remove each other's history.
- A backup is only created in a new or empty folder, never among other files, and `fast-restore disable --delete` only deletes a folder that holds nothing but the local copy.
- A backup kept inside a folder it protects is no longer backed up into itself.
- Choosing a shorter "History kept" asks before it applies.
- Backups made on Windows can now be browsed and restored on a Mac or Linux computer.

Restoring:
- The app never restores over existing files: if the chosen folder has files, they go into a new "Restored" folder inside it.
- `gbackup restore` refuses a folder that has files unless `--overwrite` is given.

Assistants:
- An assistant can no longer shorten the history rule or add a rule that leaves out everything.
- A malformed message or an internal fault no longer ends the assistant session.

Passwords and privacy:
- A generated recovery password is shown only at a terminal, never into a pipe or `--json`.
- `plan remove` keeps the recovery password in the keychain; `plan password` refuses an empty or wrong password; `plan recovery` shows the keychain's password, not the environment override.
- Problem reports and the "Report a bug" text are scrubbed more strictly; sign-in details in storage addresses no longer reach the log; the settings file is private to you.

Fixes:
- Translations no longer rewrite your own folder names, paths or error messages.
- A job that hits an internal fault ends with an error instead of leaving the app stuck.
- A failed setup shows why and keeps your answers.
- "Start at login" turned on from the command line on a Mac started the wrong program.
- Windows: Settings no longer flashes console windows.
- A daily time that does not exist on the day the clocks go forward runs an hour later instead of skipping the day; a wrong computer clock no longer stops backups for good.
- Errors that retrying cannot fix (full disk, no permission, damaged backup) are no longer retried for minutes.
- Filters: "Installed software" no longer leaves out folders merely named Windows or snap, Store app data, or Xcode archives. A chosen folder with brackets in its name is left out exactly.
- One notification per failure, not one every 15 minutes.

## 0.6.2

- Linux: GBackup now has Linux builds for Intel/AMD (x86_64) and ARM (aarch64) computers, as a `.deb` for Debian and Ubuntu and as a `.tar.gz` with an installer for other systems. The app, the command line and the system tray icon all work; the filters know where Linux keeps apps and caches.
- A recovery drive made on Linux carries the Linux app.
- **Start GBackup when I log in** in Settings (and `gbackup autostart on|off`), on Mac, Windows and Linux. It starts quietly, with only its icon in the menu bar or system tray, so scheduled backups run without opening the app.

## 0.6.1

- The problem-reports notice now asks with two plain buttons, **Yes, send problem reports** and **No, don't send**, so opting out is one obvious press. The switch is also near the top of Settings.

## 0.6.0

- Problem reports: when something goes wrong inside GBackup, it can send the error's wording, its version and your kind of system to the GBackup team, so faults get fixed quickly. The app tells you about it on first start and nothing is sent before that. Never file names, folder names, paths, backup names or passwords. One switch in Settings turns it off; `gbackup reports on|off|test` at a terminal. Every report is written to the log. See the new guide.
- Crashes are written to the log.
- The app's Guides button and the recovery drive's instruction page point to gbackupapp.com.

## 0.5.1

- Fixed: in 0.5.0 the large page titles (a backup's name, "Welcome to GBackup") were blank.
- While a backup runs, the app shows the file it has just sent or checked, the ones before it, and how many files had new data. The command line shows the file name on its progress line.
- Leaving things out is easier: **Leave out a folder…** and **Leave out a file…** choose one exact item, **Paste rules** adds a copied list, **Copy rules** copies yours for another backup or computer, and several rules can be typed at once with commas. Your own rules are now at the top of the page.

## 0.5.0

- Thirteen languages: English, Español, Deutsch, Français, Italiano, Português, Nederlands, Polski, Türkçe, 日本語, 中文, 한국어 and Tiếng Việt. The app starts in your computer's language; change it under Settings. The command line and the guides are in English.
- Recovery drive: **Make a recovery drive…** puts a full copy of a backup with all its history, a copy of GBackup and a page of steps on a USB drive, so files can be restored on any computer with no network. The recovery password is never written to it. `gbackup recovery-drive <plan> <drive>` does the same.
- **I already have a backup**: on a new or repaired computer, point GBackup at a recovery drive, or at the drive or share the old computer backed up to, type the recovery password, and take your files back. `gbackup connect <folder>` at a terminal.
- Fixed: when two backups finished within the same second, restoring "the latest" could bring back the earlier of the two.
- Fixed: long text in a backup's details now wraps inside its panel, and the icon on the Settings heading shows correctly.

## 0.4.0

- An AI assistant can now work with you on backups through `gbackup mcp`: set one up (it lists your connected drives and the filters), change its schedule, history and filters, read the log to explain a failure, reconnect a dropped share, and preview a clean-up. See the new guide.
- Donate, Report a bug and Settings are proper buttons, as are folders in the file browser. No more link-style text.
- The app uses the system's own interface font (SF Pro on macOS, Segoe UI on Windows), like the other GWorkshop apps.
- Setting up a backup now saves its password before anything is made at the destination, so a failed setup can never leave a folder nobody can open.
- The assistant never sees the recovery password. **Show recovery password** on the backup's page, and `gbackup plan recovery <name>` at a terminal, are for you.

## 0.3.2

- Settings have their own page, opened from a Settings button, with a line explaining each one. The left column now only lists your backups.
- Icons on buttons and in the file browser.

## 0.3.1

- A backup kept on a network share reconnects the share by itself when it has dropped (Mac). `gbackup reconnect <plan>` does it on request.
- The scroll bar has its own lane and no longer lies over the content.

## 0.3.0

- A walkthrough opens the first time you start the app: what to protect, what to leave out, where to keep it, how often, then check and create. Connected drives are listed for you.
- Filters: a library of ready-made filters (installed software, system clutter, temporary files, unfinished downloads, app caches, installers, logs, virtual machines, videos), each aware of Mac, Windows and Linux, plus your own names and file types.
- A log of every run, with `gbackup logs` and **Open log** in the app.
- **Report a bug** copies the version, system and recent log for a report. **Donate** link, which can be hidden.
- New icon, at the GWorkshop icon size.

## 0.2.0

- Browse inside any point in time in the app, find files by name, and restore a single file or folder.
- Versions: see every saved version of a file and restore the one you want.
- History kept: old points in time are thinned out automatically (Smart, Recent only, or Keep everything). The newest three are always kept. Existing backups stay on Keep everything until changed.
- A system notification when an automatic backup fails or goes more than three days overdue.
- The app can connect to an existing backup by asking for its recovery password.
- Command line: `ls`, `find`, `versions`, `cleanup`, `plan keep`. MCP: `browse`, `find`, `file_versions`.
- The progress ring is drawn exactly centred, with a lit marker.

## 0.1.0

First release.

- Backup plans: choose folders and a destination (a drive, a NAS share, or a storage service from the command line).
- Encrypted, deduplicated, versioned backups in the restic repository format.
- Interrupted backups continue where they stopped and send only what is missing.
- Fast restore: an optional local copy for restores with no download, with the space it needs shown before you turn it on.
- Automatic schedules that wait quietly for the destination to be connected, and for power when the battery is low.
- Verify reads the backup back and checks every stored byte.
- Files that tools re-create (dependencies, compiler output, caches) are skipped by default.
- Desktop app with live percentage, speed and time left; percentage in the menu bar and on the Dock icon.
- `gbackup` command line with `--json` output, and `gbackup mcp` for AI assistants.
