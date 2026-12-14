# Changelog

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
