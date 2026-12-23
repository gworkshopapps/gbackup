# Back up to a NAS

A NAS (Synology, QNAP, TrueNAS and similar) is a storage box on your network. It suits backups well because it is always on.

## The simple way: as a network drive

1. On the NAS, make a shared folder for backups (for example `Backups`) and a user that can write to it.
2. Connect to it from your computer:
   - **Mac:** Finder, Go, Connect to Server, then `smb://your-nas-name/Backups`
   - **Windows:** File Explorer, right-click This PC, Map network drive, then `\\your-nas-name\Backups`
3. In GBackup press **New backup**. On the page **Where to keep it**, pick the connected share from the list. If it is missing, press **Look again**.

GBackup makes its own `GBackup` folder inside the share and leaves everything else alone.

## Automatic backups and laptops

Turn on an automatic schedule. When the share is not connected (you are away from home, or the laptop just woke up), GBackup waits and shows one quiet line. As soon as the share is connected again it starts by itself.

On a Mac, GBackup also reconnects the share by itself when it has dropped, as long as the storage box answers on the network and the sign-in was saved when you first connected (tick "Remember this password in my keychain"). `gbackup reconnect <name>` does it on request.

## Backing up from away

If you reach your NAS from outside over a VPN such as Tailscale, backups work from anywhere the share is connected. They will be slower than at home.

### At home and away: more than one address

The same shared folder usually has two addresses: one on your home network (`smb://192.168.0.2/Backups`) and one over the VPN (`smb://100.x.x.x/Backups`). GBackup can know both. When the share drops, it tries each address that answers, the home network first, so the backup runs wherever you are.

On a Mac, GBackup also takes the faster road when the share is still connected over the VPN and you are back home. For the length of a backup, check or restore it makes its own connection by the home address, and it leaves yours as it is. If that does not work, it uses the connection that is there. The log says which one it took. GBackup only has to know both addresses; there is no password to save for this.

- GBackup notes by itself the address your share is connected by, each time it opens. If you have used both, there is nothing to do. The backup's page lists them under "Network addresses".
- Or add one yourself: on the backup's page, under "Network addresses", press "Add address…". On a Mac, GBackup then checks it and says whether it works; the "Check" button does it again. On the command line: `gbackup plan share <name> --add smb://192.168.0.2/Backups`.
- For GBackup to reconnect a share that has dropped altogether, the password must be in the keychain: tick "Remember this password in my keychain" when you connect in Finder.

If the link drops in the middle of a backup, GBackup waits, reconnects and carries on. If the share stays away, the backup starts again by itself as soon as it is back and only sends what is missing.

## Tips

- Give each computer its own backup. Do not point two computers at the same backup folder.
- If your NAS has snapshots, turn them on for the backup share. It is an extra layer against mistakes.
- A NAS in the same house is still one location. Consider a second backup elsewhere.
