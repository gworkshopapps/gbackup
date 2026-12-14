# Back up to a NAS

A NAS (Synology, QNAP, TrueNAS and similar) is a storage box on your network. It suits backups well because it is always on.

## The simple way: as a network drive

1. On the NAS, make a shared folder for backups (for example `Backups`) and a user that can write to it.
2. Connect to it from your computer:
   - **Mac:** Finder, Go, Connect to Server, then `smb://your-nas-name/Backups`
   - **Windows:** File Explorer, right-click This PC, Map network drive, then `\\your-nas-name\Backups`
3. In GBackup press **New backup**. Under "Where the backup goes" press **Choose** and pick the connected share.

GBackup makes its own `GBackup` folder inside the share and leaves everything else alone.

## Automatic backups and laptops

Turn on an automatic schedule. When the share is not connected (you are away from home, or the laptop just woke up), GBackup waits and shows one quiet line. As soon as the share is connected again it starts by itself.

On a Mac, GBackup also reconnects the share by itself when it has dropped, as long as the storage box answers on the network and the sign-in was saved when you first connected (tick "Remember this password in my keychain"). `gbackup reconnect <name>` does it on request.

## Backing up from away

If you reach your NAS from outside over a VPN such as Tailscale, backups work from anywhere the share is connected. They will be slower than at home. If the link drops, the next run continues from where it stopped.

## Tips

- Give each computer its own backup. Do not point two computers at the same backup folder.
- If your NAS has snapshots, turn them on for the backup share. It is an extra layer against mistakes.
- A NAS in the same house is still one location. Consider a second backup elsewhere.
