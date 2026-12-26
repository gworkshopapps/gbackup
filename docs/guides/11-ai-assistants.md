# Using GBackup with an AI assistant

GBackup can be driven by an AI assistant through the Model Context Protocol (MCP). The assistant can check on your backups, set one up with you, find and restore a file, and explain what went wrong when something fails.

## Connect it

Add GBackup to your assistant's MCP settings:

```json
{ "mcpServers": { "gbackup": { "command": "gbackup", "args": ["mcp"] } } }
```

`gbackup` is on your path after a Homebrew install. Otherwise give the full path to it.

## Things to ask

- "Are my backups healthy?"
- "Help me set up a backup of my Documents folder."
- "I deleted a file called budget last week. Can you get it back?"
- "Show me the older versions of my thesis."
- "Why did last night's backup fail?"
- "Stop backing up videos." / "Back up every six hours instead."
- "Check that my backup really works."

## What the assistant can do

| | Tools |
|---|---|
| Look | `status`, `snapshots`, `browse`, `find`, `file_versions`, `logs`, `list_places`, `list_filters`, `cleanup_preview`, `fast_restore_preview` |
| Run | `backup`, `run_due`, `verify`, `reconnect`, `recovery_drive` |
| Set up and adjust | `create_backup`, `change_backup` |
| Bring files back | `restore` |

## What it cannot do, by design

- **It never sees your recovery password.** When an assistant creates a backup, the password is saved in this computer's keychain and the assistant is told to send you to the app: select the backup and press **Show recovery password**, then write it down. From a terminal, `gbackup plan recovery <name>` shows it too. Neither works through a script or an assistant.
- **It cannot overwrite your files.** A restore through an assistant only writes into a new or empty folder.
- **It cannot delete a backup** or remove a plan.
- **It cannot shorten your history.** A history rule that keeps less than the one in place is refused, even when it would remove nothing today; so is a rule that would leave out everything. Those are yours to make, in the app or at a terminal.
- **It cannot connect to an existing backup**, because that needs the recovery password, which only you should type. Press **I already have a backup** in the app for that.
- If the keychain is unavailable, creating a backup is refused: a backup whose password nobody holds is worse than none.

Backups it creates and settings it changes are written to the log (`gbackup logs`) marked as done through an assistant; the jobs it starts appear there like any other.

## A good first conversation

> "Use GBackup to check whether anything on this computer is backed up. If not, tell me where I could keep a backup and help me set one up."

The assistant looks at what is connected, suggests a destination that is not this computer's own disk, sets up the backup with the usual filters, runs it, and tells you to save the recovery password.
