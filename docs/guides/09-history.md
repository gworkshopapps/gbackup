# How much history is kept

Every backup run is a point in time you can go back to. Kept for ever, they would slowly fill the destination, so GBackup thins out the old ones for you.

## The three choices

Select the backup and set **History kept**:

| Choice | What stays |
|---|---|
| **Smart** (recommended) | Every backup from the last 2 days, then one a day for a month, one a week for a year, and one a month for ever |
| **Recent only** | One a day for 30 days, then one a week for 12 weeks. Older versions are removed |
| **Keep everything** | Nothing is ever removed. The backup keeps growing |

New backups start on Smart. Backups made before this setting existed stay on "Keep everything" until you change it.

## What "removed" means

Only old points in time are removed, never your current files and never the newest backups: the three most recent are always kept whatever the rule says.

A file that has not changed is stored once however many points in time include it, so thinning history usually frees less space than you might expect. Space is released about a day after the clean-up, as a safety margin.

## See it before it happens

```sh
gbackup cleanup documents --preview     # what would be removed
gbackup plan keep documents smart       # or: all, recent, recent:60d:26w
gbackup cleanup documents               # do it now
```

Clean-up otherwise runs by itself after each successful backup. It waits when more of your files had to be skipped than the time before, or when a backup suddenly holds far fewer files.
