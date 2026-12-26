# What gets left out

A backup does not need everything on your computer. GBackup comes with ready-made filters for the things most people would rather not store, and lets you add your own.

Leaving something out never touches the original. It only means that thing is not copied into the backup.

## The ready-made filters

Ticked for new backups:

| Filter | What it leaves out |
|---|---|
| **Installed software** | Apps and programs you can download again. Your documents and each app's settings are still backed up |
| **System clutter** | Hidden files the computer makes for itself, the Trash or Recycle Bin |
| **Temporary and lock files** | Scratch files programs leave while a document is open |
| **Unfinished downloads** | Partly downloaded files |
| **App caches** | Copies apps keep to load faster. They rebuild themselves |
| **Developer build files** | Dependency folders and compiler output. Source code is always kept |

Off unless you tick them:

| Filter | What it leaves out |
|---|---|
| **Installers** | Setup files you downloaded to install something |
| **Log files** | Running diaries programs write |
| **Virtual machines and disk images** | Whole computers and discs stored as single huge files |
| **Videos** | Movie files, for when you keep videos elsewhere and are short on space |

Each filter knows where Mac, Windows and Linux keep these things, so "Installed software" means the Applications folder on a Mac, Program Files on Windows, and Snap and Flatpak apps on Linux.

None of the ticked filters ever leaves out documents, photos, music or video.

## Changing them

**When setting up:** the walkthrough's second page, "What to leave out".

**Later:** select the backup and press **Change…** next to "Left out".

Changes apply from the next backup. Files already backed up stay in the older points in time until those are thinned out.

## Your own

Your own rules are at the top of the same page.

**One particular folder or file:** press **Leave out a folder…** or **Leave out a file…** and choose it. Only that one is left out, even if something else has the same name.

**A name or a file type, wherever it is:** type it and press **Add**. To add several at once, separate them with commas.

| You type | It leaves out |
|---|---|
| `Old Stuff` | any folder or file with that name |
| `*.psd` or `.psd` | every file of that type |
| `Projects/archive` | that folder inside any Projects folder |
| `Old Stuff, *.psd, *.tmp` | all three |

**Copying rules to another backup or computer:** press **Copy rules**. Your rules are copied one per line. In the other backup, press **Paste rules**. You can also keep the list in a text file, or paste a list someone sent you.

## From the command line

```sh
gbackup filters                                   # the list, with examples for this computer
gbackup plan filter documents                     # what this backup leaves out now
gbackup plan filter documents --on videos --off apps
gbackup plan filter documents --skip '*.psd' --skip 'Old Stuff'
gbackup plan filter documents --unskip '*.psd'
```

When creating a plan, `--filter <name>` chooses filters, `--no-filters` starts with none (developer build files are then included too), and `--exclude` adds your own.

## If you back up the Applications folder on purpose

"Installed software" would leave its contents out. Untick that filter for that backup.
