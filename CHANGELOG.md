# Changelog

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
