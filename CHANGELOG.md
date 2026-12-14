# Changelog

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
