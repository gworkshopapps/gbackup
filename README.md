# GBackup

**Simple, reliable backups for Mac, Windows and Linux.** Pick the folders you care about and where to keep the copy. GBackup encrypts them, keeps a history you can go back to, picks up where it left off if the connection drops, and shows you exactly what it is doing while it works.

[![Latest release](https://img.shields.io/github/v/release/gworkshopapps/gbackup?label=download&color=1a73e8)](https://github.com/gworkshopapps/gbackup/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/gworkshopapps/gbackup/total?color=1a73e8)](https://github.com/gworkshopapps/gbackup/releases)

[**Download**](https://github.com/gworkshopapps/gbackup/releases/latest) · [Guides](https://gbackupapp.com/docs/) · [Support](https://gworkshop.app/support/)

![GBackup](docs/screenshot.png)

## What it does

- **Backs up to what you have:** an external drive, a NAS share, or (from the command line) S3-compatible storage, SFTP, WebDAV and other services.
- **Encrypted and versioned:** each run is a point in time you can restore. Nobody can read the backup without your recovery password.
- **Picks up where it stopped:** close the laptop or lose the connection, and the next run sends only what is missing.
- **Shows its work:** percentage, speed and time left in the window, the menu bar and on the Dock icon.
- **Fast restore:** optionally keep a local copy so restores need no download. It tells you how much space that takes before you turn it on.
- **Runs by itself:** hourly or daily schedules that wait quietly when the drive is unplugged or the battery is low, and start when things are ready.
- **Find and restore one file:** browse inside any point in time, search by name, and see every saved version of a file.
- **Keeps itself tidy:** old points in time are thinned out automatically, so the backup does not grow for ever.
- **Proves it works:** a weekly check by itself, and Verify, which reads back every stored byte.
- **Tells you when something is wrong:** a notification when an automatic backup fails or goes overdue, and silence otherwise.
- **A walkthrough for your first backup:** five short pages, with your connected drives listed for you.
- **Leaves out what you can get again:** ready-made filters for installed apps, caches, temporary files and more, aware of Mac, Windows and Linux. Add your own names and file types.
- **Ready for a lost computer:** make a recovery drive (a full copy of the backup, the app and the steps on a USB drive), and on a new computer press *I already have a backup* to take your files back.
- **Mac, Windows and Linux.**
- **Thirteen languages:** English, Spanish, German, French, Italian, Portuguese, Dutch, Polish, Turkish, Japanese, Chinese, Korean and Vietnamese.
- **Open format:** backups are stored in the [restic](https://restic.net) repository format, so the free `restic` tool can read them with the same password.

## Install

### macOS (Apple silicon)

With [Homebrew](https://brew.sh):

```sh
brew tap gworkshopapps/tap
brew install --cask gbackup
```

That installs the app and the `gbackup` command. Or download `GBackup-<version>-macOS.dmg` from the [latest release](../../releases/latest), open it and drag GBackup to Applications. It is signed and notarized by Apple.

macOS keeps Photos, Mail, Messages and some other folders locked until you turn on Full Disk Access for GBackup. GBackup asks for it when you set up a backup and shows you where to click.

### Windows 10 / 11 (64-bit)

Download `GBackup-<version>-Windows-setup.exe` from the [latest release](../../releases/latest) and open it. It installs for your user only, with no administrator rights. `/S` installs without any window. Uninstalling, under Installed apps, removes the program only: your backups, settings and saved passwords stay.

Already using the unzipped version? Run the setup; scheduled backups, settings and passwords carry over. Then you can delete the unzipped folder.

Portable version: `GBackup-<version>-Windows-x64.zip`. Unzip it anywhere. `gbackup.exe` is the command line; `GBackup-App.exe` is the app.

The command line is tested on Windows. The Windows app is an early preview. The Windows files are signed by Fill in the Blank, LLC (since 0.7.17). SmartScreen may still ask before the first start: **More info → Run anyway**.

### Linux (x86_64 and ARM)

Debian, Ubuntu and their relatives: download `GBackup-<version>-Linux-x86_64.deb` (or `-aarch64.deb`) from the [latest release](../../releases/latest) and install it:

```
sudo apt install ./GBackup-<version>-Linux-x86_64.deb
```

Any other system: download the `.tar.gz`, unpack it and run `sh install.sh`. It installs for your user only, with no administrator rights; `sh install.sh --remove` takes it away again.

GBackup needs GTK 3, which desktop systems have. For the system tray icon it uses libayatana-appindicator3; without it the app still works.

Tested on Debian 13 with Xfce. Not code-signed.

`SHA256SUMS.txt` in each release lists a checksum for every file.

## Getting started

Open GBackup, press **New backup**, and follow the five short pages. The [first backup guide](docs/guides/01-first-backup.md) walks through it.

When you create a backup you are shown a **recovery password**. Save it somewhere safe. It is the only way to open the backup if this computer is lost, and nobody can recover it for you.

## Command line

Everything the app does is also a command, with `--json` output for scripts.

```sh
gbackup plan add documents --source ~/Documents --to /Volumes/Backups/GBackup/documents --schedule daily@02:00
gbackup backup documents
gbackup status
gbackup restore documents --to ~/restored
gbackup check documents --full
```

## AI assistants

`gbackup mcp` serves the Model Context Protocol, so an AI assistant can check on your backups, set one up with you, find and restore a file, and explain a failure. It never sees your recovery password and cannot overwrite your files. See [Using GBackup with an AI assistant](docs/guides/11-ai-assistants.md).

## Build it yourself

You need a recent stable [Rust](https://rustup.rs).

```sh
cargo build --release -p gbackup -p gbackup-app
```

The binaries are `target/release/gbackup` and `target/release/gbackup-app`. On macOS, `scripts/bundle-mac.sh` makes `dist/GBackup.app`.

## Licence

Free to download and use. See [LICENSE](LICENSE) and [THIRD_PARTY.md](THIRD_PARTY.md).

Part of [GWorkshop](https://gworkshop.app/).
