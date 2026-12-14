# Back up to cloud storage

> **Preview.** The engine supports these services, but as of this version we have only tested folder destinations (drives and network shares) end to end. Cloud destinations are set up from the command line for now, and you should run **Verify** after your first cloud backup. A guided setup in the app is planned.

A cloud copy protects you when the computer and the home backup are lost together.

## What works

Any S3-compatible storage (Amazon S3, Backblaze B2, Wasabi, Cloudflare R2, MinIO), plus SFTP servers, WebDAV, Google Cloud Storage and Azure. With `rclone` installed, anything rclone supports.

Your files are encrypted on your computer before they leave it. The storage provider only ever holds encrypted data.

## Example: S3-compatible storage

Create a bucket with your provider and an access key that can read and write it, then:

```sh
export AWS_ACCESS_KEY_ID=your-key-id
export AWS_SECRET_ACCESS_KEY=your-secret

gbackup plan add documents-cloud \
  --source ~/Documents \
  --to opendal:s3 \
  --option bucket=my-backups \
  --option root=/documents \
  --option region=us-east-1 \
  --schedule daily@02:00
```

For providers other than Amazon, add `--option endpoint=https://...` with the address your provider gives you.

## Example: a server you own, over SFTP

```sh
gbackup plan add documents-server \
  --source ~/Documents \
  --to opendal:sftp \
  --option endpoint=ssh://backup.example.com:22 \
  --option user=backup \
  --option root=/srv/backups/documents
```

## Then

```sh
gbackup backup documents-cloud
gbackup check documents-cloud --full
```

The first upload can take a long time. It is safe to interrupt: the next run sends only what is missing.

## Costs

Providers charge for storage, and some charge for downloads. GBackup only uploads what changed, so after the first run daily backups are small.
