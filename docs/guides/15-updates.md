# Keeping GBackup up to date

GBackup updates itself. You do not need to download anything.

## What happens

GBackup looks for a newer version when it opens, and every six hours while it stays open. When there is one, it downloads it, checks it, and puts it in place in the background. The button beside Donate, above Settings, then reads **Restart to update**. Only an urgent update, such as a security fix, also opens a box. Press the button when it suits you; otherwise the new version is simply used the next time GBackup opens.

A running backup is not interrupted by an update.

## How the download is checked

Before anything is replaced, GBackup checks the download against the list of checksums published with the release. That list must carry our own signature, made with a key that is not kept on GitHub. On a Mac it also checks that the new app is signed by the same developer as the one you have. A download that fails either check is thrown away and your current version stays as it is.

## Doing it by hand

In **Settings**, under **Updates**:

| Setting | What it does |
|---|---|
| Look for new versions | Off: GBackup never looks. |
| Install updates by themselves | Off: GBackup tells you about a new version with an **Update to version…** button, and one press downloads it, installs it and opens GBackup again. |
| Check now | Looks straight away. |

**Help**, then **Check for updates**, does the same as Check now.

At a terminal:

```sh
gbackup update --check   # is there a newer version?
gbackup update           # install it
```

## Installed another way

- **Windows setup and the portable .zip:** both update themselves. Running a newer setup over the installed one works too.
- **Homebrew (Mac):** `brew upgrade --cask gbackup` also works, and GBackup's own update is fine to use too.
- **The .deb package (Linux):** the system's installer owns those files, so GBackup shows the download page instead of replacing them itself.

## What the check sends

The check asks GitHub for the latest version number. It sends nothing about you, your computer or your backups.
