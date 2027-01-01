# End-to-end test of the gbackup CLI on Windows. Uses only a temp folder; no keychain.
$ErrorActionPreference = 'Stop'
$G = Join-Path $PSScriptRoot '..\target\release\gbackup.exe'
$T = Join-Path $env:TEMP ("gbackup-test-" + [guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory -Force "$T\src\sub","$T\src\node_modules" | Out-Null
$env:GBACKUP_HOME = "$T\home"; $env:GBACKUP_PASSWORD = 'test-pass-123'; $env:GBACKUP_NO_KEYCHAIN = '1'
$env:GBACKUP_REPORT_URL = 'http://127.0.0.1:9/api/error'   # problem reports made by this test never leave this computer
$fail = 0
function Check($name, $ok) { if ($ok) { "PASS  $name" } else { "FAIL  $name"; $script:fail++ } }
function Hashes($dir) { Get-ChildItem $dir -Recurse -File | Where-Object { $_.FullName -notmatch 'node_modules' } | ForEach-Object { $_.FullName.Substring($dir.Length) + ' ' + (Get-FileHash $_.FullName -Algorithm SHA256).Hash } | Sort-Object }

$rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
1..5 | ForEach-Object { $b = New-Object byte[] 3000000; $rng.GetBytes($b); [IO.File]::WriteAllBytes("$T\src\f$_.bin", $b) }
Set-Content "$T\src\sub\note.txt" 'hello'; Set-Content "$T\src\node_modules\x.js" 'junk'

& $G plan add docs -s "$T\src" --to "$T\repo" --fast-restore "$T\fast" | Out-Null
Check 'plan add' ($LASTEXITCODE -eq 0)
& $G -q backup docs; Check 'first backup' ($LASTEXITCODE -eq 0)
Add-Content "$T\src\sub\note.txt" 'changed'
& $G -q backup docs; Check 'second backup' ($LASTEXITCODE -eq 0)
$snaps = (& $G -q --json snapshots docs | ConvertFrom-Json).snapshots
Check 'two restore points' ($snaps.Count -eq 2)
Check 'fast restore flagged' ($snaps[1].fast_restore -eq $true)
& $G -q restore docs --to "$T\out" | Out-Null; Check 'restore' ($LASTEXITCODE -eq 0)
Check 'restored files identical' (-not (Compare-Object (Hashes "$T\src") (Hashes "$T\out")))
Check 'build files skipped' (-not (Test-Path "$T\out\node_modules"))
& $G -q check docs --full | Out-Null; Check 'verify every byte' ($LASTEXITCODE -eq 0)
# Looking inside a backup.
$ls = (& $G -q --json ls docs | ConvertFrom-Json).listing
Check 'browse lists the top folder' (($ls.entries | Where-Object { $_.name -eq 'sub' -and $_.is_dir }) -and ($ls.entries | Where-Object { $_.name -eq 'f1.bin' }))
$found = (& $G -q --json find docs NOTE | ConvertFrom-Json).matches
Check 'find by name' ($found.Count -eq 1 -and $found[0].name -eq 'note.txt')
$deeper = (& $G -q --json ls docs ("latest:" + ($ls.entries | Where-Object { $_.name -eq 'sub' }).path) | ConvertFrom-Json).listing
Check 'browse into a folder' ($deeper.entries.Count -eq 1 -and $deeper.entries[0].name -eq 'note.txt')
$vers = (& $G -q --json versions docs $found[0].path | ConvertFrom-Json).versions
Check 'two versions of the changed file' ($vers.Count -eq 2)
& $G -q restore docs ($vers[1].snapshot + ':' + $found[0].path) --to "$T\oldver" | Out-Null
Check 'restore the older version' ((Get-Content "$T\oldver\note.txt" -Raw).Trim() -eq 'hello')

Rename-Item "$T\repo" 'repo.gone'
$r = & $G -q --json restore docs --to "$T\out2" | ConvertFrom-Json
Check 'offline restore from fast copy' ($r.restore.source -eq 'fast_restore' -and -not (Compare-Object (Hashes "$T\src") (Hashes "$T\out2")))
Rename-Item "$T\repo.gone" 'repo'

# Interrupted backup resumes instead of starting over.
New-Item -ItemType Directory -Force "$T\big" | Out-Null
1..12 | ForEach-Object { $b = New-Object byte[] 50000000; $rng.GetBytes($b); [IO.File]::WriteAllBytes("$T\big\b$_.bin", $b) }
& $G plan add big -s "$T\big" --to "$T\bigrepo" | Out-Null
$p = Start-Process $G -ArgumentList '-q','backup','big' -PassThru -WindowStyle Hidden
$sw = [Diagnostics.Stopwatch]::StartNew()
while ($sw.Elapsed.TotalSeconds -lt 120) {
  $size = (Get-ChildItem "$T\bigrepo" -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
  if ($size -ge 250MB -or $p.HasExited) { break }
  Start-Sleep -Milliseconds 100
}
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
"      killed at $([math]::Round($size/1MB)) MB"
$r = & $G -q --json backup big | ConvertFrom-Json
$added = $r.backups[0].destination.bytes_added
"      rerun sent $([math]::Round($added/1MB)) MB of 600"
Check "resume sent only the missing part (stopped at $([math]::Round($size/1MB)) MB, then sent $([math]::Round($added/1MB)) MB)" ($added -lt 450MB -and $added -gt 0)
& $G -q restore big --to "$T\bigout" | Out-Null
Check 'resumed backup restores identical' (-not (Compare-Object (Hashes "$T\big") (Hashes "$T\bigout")))
& $G -q check big --full | Out-Null; Check 'resumed backup verifies' ($LASTEXITCODE -eq 0)

# Filters: ready-made ones and the user's own.
New-Item -ItemType Directory -Force "$T\fsrc\Program Files\Tool","$T\fsrc\Work","$T\fsrc\Old Stuff" | Out-Null
Set-Content "$T\fsrc\Program Files\Tool\tool.exe" 'app'; Set-Content "$T\fsrc\Thumbs.db" 'junk'
Set-Content "$T\fsrc\Work\~`$report.docx" 'lock'; Set-Content "$T\fsrc\Work\movie.crdownload" 'part'; Set-Content "$T\fsrc\Work\report.docx" 'real'
Set-Content "$T\fsrc\Work\poster.psd" 'art'; Set-Content "$T\fsrc\Old Stuff\a.txt" 'old'; Set-Content "$T\fsrc\Work\clip.mp4" 'vid'
& $G plan add filt -s "$T\fsrc" --to "$T\frepo" --exclude '*.psd' --exclude 'Old Stuff' | Out-Null
& $G -q backup filt | Out-Null; & $G -q restore filt --to "$T\fout" | Out-Null
Check 'real work is kept' ((Test-Path "$T\fout\Work\report.docx") -and (Test-Path "$T\fout\Work\clip.mp4"))
Check 'installed software is left out' (-not (Test-Path "$T\fout\Program Files"))
Check 'system clutter is left out' (-not (Test-Path "$T\fout\Thumbs.db"))
Check 'lock files and unfinished downloads are left out' (-not (Test-Path "$T\fout\Work\~`$report.docx") -and -not (Test-Path "$T\fout\Work\movie.crdownload"))
Check 'own patterns are left out' (-not (Test-Path "$T\fout\Work\poster.psd") -and -not (Test-Path "$T\fout\Old Stuff"))
& $G -q plan filter filt --on videos --off apps --unskip '*.psd' | Out-Null
& $G -q backup filt | Out-Null; & $G -q restore filt --to "$T\fout2" | Out-Null
Check 'switching filters changes the next backup' (-not (Test-Path "$T\fout2\Work\clip.mp4") -and (Test-Path "$T\fout2\Program Files\Tool\tool.exe") -and (Test-Path "$T\fout2\Work\poster.psd"))
$log = (& $G logs -n 400) -join "`n"
Check 'the log records what happened' ($log -match '\[filt\] backup to .* finished')
Check 'the log never holds the password' (-not (Select-String -Path "$env:GBACKUP_HOME\logs\*" -Pattern 'test-pass-123' -Quiet))

# Keep rule: 40 simulated daily backups, then thin them out.
New-Item -ItemType Directory -Force "$T\hist" | Out-Null; Set-Content "$T\hist\a.txt" 'one'
& $G plan add hist -s "$T\hist" --to "$T\histrepo" --keep all | Out-Null
40..1 | ForEach-Object { $env:GBACKUP_TEST_SNAPSHOT_TIME = (Get-Date).ToUniversalTime().AddDays(-$_).ToString('yyyy-MM-ddT12:00:00Z') + '[UTC]'; & $G -q backup hist | Out-Null }
Remove-Item Env:GBACKUP_TEST_SNAPSHOT_TIME
& $G -q backup hist | Out-Null
$before = (& $G -q --json snapshots hist | ConvertFrom-Json).snapshots.Count
& $G -q plan keep hist recent:10d:2w | Out-Null
$pre = (& $G -q --json cleanup hist --preview | ConvertFrom-Json).cleanup
$mid = (& $G -q --json snapshots hist | ConvertFrom-Json).snapshots.Count
Check 'preview removes nothing' ($mid -eq $before -and $pre.removed -gt 0)
& $G -q cleanup hist | Out-Null
$after = (& $G -q --json snapshots hist | ConvertFrom-Json).snapshots.Count
"      $before points in time, $after after clean-up"
Check 'clean-up thins history as previewed' ($after -eq $pre.kept -and $after -lt $before -and $after -ge 3)
& $G -q check hist --full | Out-Null; Check 'backup verifies after clean-up' ($LASTEXITCODE -eq 0)
& $G -q restore hist --to "$T\histout" | Out-Null
Check 'newest restore intact after clean-up' ((Get-Content "$T\histout\a.txt" -Raw).Trim() -eq 'one')

# Nothing the person already has is written over, and a backup is never made among other files.
cmd /c "`"$G`" -q restore docs --to `"$T\out`" >nul 2>nul"
Check 'restore refuses a folder that has files' ($LASTEXITCODE -ne 0)
& $G -q restore docs --to "$T\out" --overwrite | Out-Null
Check 'restore --overwrite is the deliberate way' ($LASTEXITCODE -eq 0)
New-Item -ItemType Directory -Force "$T\busyfolder" | Out-Null; Set-Content "$T\busyfolder\keep.txt" 'mine'
cmd /c "`"$G`" plan add mixed -s `"$T\src`" --to `"$T\busyfolder`" >nul 2>nul"
Check 'a backup is not created among other files' ($LASTEXITCODE -ne 0 -and (Test-Path "$T\busyfolder\keep.txt") -and -not (Test-Path "$T\busyfolder\config"))

# A rule that names one exact folder or file leaves out only that one.
New-Item -ItemType Directory -Force "$T\exact\keep","$T\exact\Old Stuff","$T\exact\sub\Old Stuff" | Out-Null
Set-Content "$T\exact\keep\a.txt" 'a'; Set-Content "$T\exact\Old Stuff\b.txt" 'b'; Set-Content "$T\exact\sub\Old Stuff\c.txt" 'c'; Set-Content "$T\exact\keep\private.key" 'd'
$ex = (Resolve-Path "$T\exact").Path
& $G plan add exact -s "$T\exact" --to "$T\exactrepo" | Out-Null
& $G -q plan filter exact --skip "$ex\Old Stuff" --skip "$ex\keep\private.key" | Out-Null
& $G -q backup exact | Out-Null; & $G -q restore exact --to "$T\exactout" | Out-Null
Check 'a rule for one exact folder leaves out only that folder' (-not (Test-Path "$T\exactout\Old Stuff") -and (Test-Path "$T\exactout\sub\Old Stuff\c.txt"))
Check 'a rule for one exact file leaves out only that file' (-not (Test-Path "$T\exactout\keep\private.key") -and (Test-Path "$T\exactout\keep\a.txt"))

# Problem reports: nothing is tried before the person agrees.
$status = (& $G reports) -join ' '
cmd /c "`"$G`" reports test >nul 2>nul"
Check 'no problem report before the person has agreed' ($status -match 'waiting for your say' -and $LASTEXITCODE -ne 0)
& $G reports on | Out-Null
$out = (cmd /c "`"$G`" reports test 2>&1") -join ' '
Check 'after agreeing, a report is attempted' ($out -match 'could not be sent')
Check 'the attempt is written to the log' (((& $G logs) -join ' ') -match 'problem report could not be sent')
& $G reports off | Out-Null
Check 'switched off again' (((& $G reports) -join ' ') -match 'are off')

# Start at login: on writes the user's Run entry, off takes it away. Skipped where it is already on.
if (((& $G autostart) -join ' ') -match 'does not start by itself') {
    & $G autostart on | Out-Null
    Check 'start at login can be turned on' ((& $G --json autostart | ConvertFrom-Json).start_at_login -eq $true)
    & $G autostart off | Out-Null
    Check 'and off again, leaving nothing behind' ((& $G --json autostart | ConvertFrom-Json).start_at_login -eq $false)
}

# The daily check: a scheduled task, asked for and taken away. Skipped where a real one is in place.
function DailyTask { Get-ScheduledTask -TaskName 'GBackup daily check' -ErrorAction SilentlyContinue }
if (-not (DailyTask)) {
    Check 'no daily check before it is asked for' ((& $G --json daily-check | ConvertFrom-Json).daily_check -eq $false)
    & $G plan schedule docs daily@12:00 | Out-Null; & $G daily-check on | Out-Null
    $task = DailyTask
    Check 'the daily check can be turned on' ($task -and $task.Actions[0].Arguments -eq '--check-overdue' -and $task.Triggers[0].EndBoundary -and (& $G --json daily-check | ConvertFrom-Json).daily_check -eq $true)
    # A task the person deleted stays away. One that ended by itself (computer off for a month) comes back.
    $mark = "$env:GBACKUP_HOME\state\daily-check"
    function MarkDaysAgo($days) { $app = (Get-Content $mark)[0]; [IO.File]::WriteAllText($mark, "$app`n" + ([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - $days * 86400)) }
    Unregister-ScheduledTask -TaskName 'GBackup daily check' -Confirm:$false; MarkDaysAgo 8; & $G setup installed | Out-Null
    Check 'a daily check the person deleted stays away' (-not (DailyTask))
    MarkDaysAgo 31; & $G setup installed | Out-Null
    Check 'a daily check that ended by itself comes back' ([bool](DailyTask))
    & $G daily-check off | Out-Null
    Check 'and off again, leaving no task behind' (-not (DailyTask))
    & $G plan schedule docs off | Out-Null
}

# Recovery drive: a full copy that restores on another computer with nothing else.
New-Item -ItemType Directory -Force "$T\usb" | Out-Null
& $G -q recovery-drive hist "$T\usb" | Out-Null
Check 'make a recovery drive' ($LASTEXITCODE -eq 0 -and (Test-Path "$T\usb\GBackup Recovery\START HERE.html") -and (Test-Path "$T\usb\GBackup Recovery\backup\config"))
Check 'the recovery drive holds no password' (-not (Select-String -Path "$T\usb\GBackup Recovery\START HERE.html","$T\usb\GBackup Recovery\backup-details.json" -Pattern 'test-pass-123' -Quiet))
$again = (& $G -q --json recovery-drive hist "$T\usb" | ConvertFrom-Json)
Check 'making it again adds nothing twice' ($again.points_added -eq 0 -and $again.points_in_time -eq $after)
$home1 = $env:GBACKUP_HOME; $env:GBACKUP_HOME = "$T\home2"
& $G -q connect "$T\usb" | Out-Null
Check 'another computer connects to the drive' ($LASTEXITCODE -eq 0 -and (& $G -q --json snapshots hist | ConvertFrom-Json).snapshots.Count -eq $after)
& $G -q restore hist --to "$T\fromusb" | Out-Null
Check 'files restored from the drive are right' ((Get-Content "$T\fromusb\a.txt" -Raw).Trim() -eq 'one')
& $G -q check hist --full | Out-Null; Check 'the drive verifies byte for byte' ($LASTEXITCODE -eq 0)
$env:GBACKUP_HOME = "$T\home3"; $pw = $env:GBACKUP_PASSWORD; $env:GBACKUP_PASSWORD = 'not-it'
cmd /c "`"$G`" -q connect `"$T\usb`" >nul 2>nul"
Check 'a wrong password does not connect' ($LASTEXITCODE -ne 0)
$env:GBACKUP_PASSWORD = $pw; $env:GBACKUP_HOME = $home1

# Renaming: the points in time and the next backup follow the new name.
$before = (& $G -q --json snapshots hist | ConvertFrom-Json).snapshots.Count
& $G -q plan rename hist papers | Out-Null
Check 'rename a backup' ($LASTEXITCODE -eq 0 -and ((& $G plan list) -match '^papers ') -and -not ((& $G plan list) -match '^hist '))
Check 'a renamed backup keeps its points in time' ((& $G -q --json snapshots papers | ConvertFrom-Json).snapshots.Count -eq $before)
& $G -q backup papers | Out-Null
Check 'a renamed backup keeps backing up into the same history' ((& $G -q --json snapshots papers | ConvertFrom-Json).snapshots.Count -eq ($before + 1))
cmd /c "`"$G`" -q plan rename papers `"my papers`" >nul 2>nul"
Check 'a name with spaces is refused' ($LASTEXITCODE -ne 0)

# One more folder for a backup that already exists.
New-Item -ItemType Directory -Force "$T\extra\in" | Out-Null; Set-Content "$T\extra\m.txt" 'more'
& $G plan add more -s "$T\src" --to "$T\morerepo" | Out-Null; & $G -q backup more | Out-Null
& $G -q plan folders more --add "$T\extra" | Out-Null; & $G -q backup more | Out-Null
& $G -q restore more --to "$T\two" | Out-Null
Check 'a folder added later is in the next backup, beside the first' (@(Get-ChildItem "$T\two" -Recurse -Filter m.txt).Count -eq 1 -and @(Get-ChildItem "$T\two" -Recurse -Filter note.txt).Count -eq 1)
$again = & $G -q --json plan folders more --add "$T\extra" --add "$T\extra\in" | ConvertFrom-Json
Check 'adding it again, or a folder inside it, changes nothing' ($again.added.Count -eq 0 -and $again.folders.Count -eq 2)
& $G -q restore more ((& $G -q --json snapshots more | ConvertFrom-Json).snapshots[0].id) --to "$T\one" | Out-Null
Check 'a point in time from before restores as it was' ((Test-Path "$T\one\sub\note.txt") -and @(Get-ChildItem "$T\one" -Recurse -Filter m.txt).Count -eq 0)
Rename-Item "$T\extra" extra-gone
cmd /c "`"$G`" -q backup more >nul 2>`"$T\gone.err`""; $said = Get-Content "$T\gone.err" -Raw
Check 'a folder that is gone stops the backup and says what to do' ($said -match 'take it out of this backup')
$gone = (& $G -q --json plan folders more | ConvertFrom-Json).folders | Where-Object { $_ -match 'extra$' }
& $G -q plan folders more --remove $gone | Out-Null; & $G -q backup more | Out-Null
Check 'taken out, the backup goes on' ($LASTEXITCODE -eq 0)
& $G -q plan remove more | Out-Null

# What is stored goes out of reach in the middle of a restore (a drive unplugged, a laptop that left the network) and comes back.
& $G plan add away -s "$T\src" --to "$T\awayrepo" | Out-Null; & $G -q backup away | Out-Null
Rename-Item "$T\awayrepo\data" 'data.away'
$back = Start-Job { param($t) Start-Sleep 3; Rename-Item "$t\awayrepo\data.away" 'data' } -ArgumentList $T
cmd /c "`"$G`" -q restore away --to `"$T\late`" >nul 2>nul"
Check 'a restore waits for a backup that went out of reach and carries on' ($LASTEXITCODE -eq 0 -and -not (Compare-Object (Hashes "$T\src") (Hashes "$T\late")))
Wait-Job $back | Out-Null; Rename-Item "$T\awayrepo\data" 'data.away'
cmd /c "`"$G`" -q restore away --to `"$T\never`" >nul 2>`"$T\never.err`""
$said = Get-Content "$T\never.err" -Raw
Check 'one that cannot finish says in plain words that the files are not complete' ($LASTEXITCODE -ne 0 -and $said -match 'are not complete' -and $said -notmatch 'unwrap|panicked')
Rename-Item "$T\awayrepo\data.away" 'data'; & $G -q plan remove away | Out-Null

# A destination that stays away is reported as not connected, and the backup runs again once it is back.
Rename-Item "$T\histrepo" 'histrepo.gone'; $env:GBACKUP_WAIT_SECS = '3'
cmd /c "`"$G`" -q backup papers >nul 2>nul"
Check 'a destination that stays away is reported as not connected' ($LASTEXITCODE -ne 0 -and ((Get-Content "$env:GBACKUP_HOME\state\papers.json" -Raw) -match 'waiting_for_destination.*true'))
Rename-Item "$T\histrepo.gone" 'histrepo'; Remove-Item Env:GBACKUP_WAIT_SECS
& $G -q backup papers | Out-Null
Check 'and the backup runs again once it is back' ($LASTEXITCODE -eq 0 -and -not ((Get-Content "$env:GBACKUP_HOME\state\papers.json" -Raw) -match 'waiting_for_destination.*true'))
& $G -q plan share papers --add smb://100.79.0.1/Backups --add smb://u@192.168.0.2/Backups | Out-Null
$sh = (& $G -q --json plan share papers | ConvertFrom-Json).addresses
Check 'a share can have several addresses, the home network first' ($sh.Count -eq 2 -and $sh[0] -eq 'smb://u@192.168.0.2/Backups')
cmd /c "`"$G`" -q plan share papers --add nonsense >nul 2>nul"
Check 'a wrong address is refused' ($LASTEXITCODE -ne 0)

# A backup kept inside the folder it protects never backs itself up.
New-Item -ItemType Directory -Force "$T\self" | Out-Null; Copy-Item "$T\src\f1.bin" "$T\self"
& $G -q plan add self -s "$T\self" --to "$T\self\keep" --fast-restore "$T\self\local" | Out-Null
1..3 | ForEach-Object { Add-Content "$T\self\n.txt" "$_"; & $G -q backup self | Out-Null }
$st = (& $G -q --json status | ConvertFrom-Json).plans | Where-Object { $_.plan.name -eq 'self' }
Check 'a backup inside its own folder is not backed up into itself' ($st.state.last_files -eq 2)
# Going back up one folder, and one file, by the paths a listing gives.
$top = (& $G -q --json ls docs | ConvertFrom-Json).listing
Check 'a path from a listing opens the folder' ((& $G -q --json ls docs "latest:$($top.path)\sub" | ConvertFrom-Json).listing.entries.Count -ge 1)

# Damaged small files that hold the backup together: found on the drive, worked around, and nothing written for it.
$M = "$T\md"; $first = $env:GBACKUP_HOME
function Quiet($rest) { cmd /c "`"$G`" -q $rest >nul 2>nul"; $LASTEXITCODE }
function Same($a, $b) { -not (Compare-Object @(Hashes $a) @(Hashes $b)) }
function FromNew { # a computer that has never seen the backup
  Remove-Item "$M\h2","$M\o2" -Recurse -Force -ErrorAction SilentlyContinue; $env:GBACKUP_HOME = "$M\h2"
  $null = Quiet "connect `"$M\r`""; $null = Quiet "restore md --to `"$M\o2`""; $env:GBACKUP_HOME = $first
  (Test-Path "$M\o2") -and (Same "$M\s" "$M\o2") }
foreach ($kind in 'index','snapshots','keys') {
  Remove-Item $M -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$M\s" | Out-Null; $null = Quiet 'plan remove md'
  $null = Quiet "plan add md -s `"$M\s`" --to `"$M\r`""
  1..3 | ForEach-Object { $b = New-Object byte[] 40000; $rng.GetBytes($b); [IO.File]::WriteAllBytes("$M\s\f$_", $b); $null = Quiet 'backup md' }
  Check "${kind}: a sound backup passes" ((Quiet 'check md --full') -eq 0)
  if ($kind -eq 'keys') {
    Rename-Item "$M\r" 'away'; $said = cmd /c "`"$G`" check md 2>&1" | Out-String; Rename-Item "$M\away" 'r'
    Check 'a drive that is away is called that' ($said -match 'is not connected, or another drive')
    Rename-Item "$M\r\config" 'config-x'; $said = cmd /c "`"$G`" check md 2>&1" | Out-String; Rename-Item "$M\r\config-x" 'config'
    Check 'a missing config file is called that' ($said -match 'config.* is missing from the backup')
  }
  $f = (Get-ChildItem "$M\r\$kind" -Recurse -File | Sort-Object LastWriteTime | Select-Object -First 1).FullName
  Set-ItemProperty $f IsReadOnly $false; $b = [IO.File]::ReadAllBytes($f); $b[[int]($b.Length / 2)] = $b[[int]($b.Length / 2)] -bxor 1; [IO.File]::WriteAllBytes($f, $b)
  Check "${kind}: one changed byte is found although this computer has copies" ((Quiet 'check md --full') -ne 0)
  if ($kind -ne 'keys') {
    $before = Hashes "$M\r"
    icacls "$M\r" /deny "${env:USERNAME}:(OI)(CI)(WD,AD,DC,DE)" /T /Q | Out-Null
    Check "${kind}: a new computer reads the rest, where nothing may be written" (FromNew)
    icacls "$M\r" /remove:d "$env:USERNAME" /T /Q | Out-Null
    [IO.File]::WriteAllBytes($f, $b[0..50]); $before = Hashes "$M\r"; Remove-Item "$first\cache" -Recurse -Force
    Check "${kind}: the same with the file cut short and no copy here" ((Quiet "restore md --to `"$M\o1`"") -eq 0 -and (Same "$M\s" "$M\o1") -and (FromNew))
    Check "${kind}: nothing was changed in the backup for it" (-not (Compare-Object $before (Hashes "$M\r")))
    Check "${kind}: the next backup goes on, and the page is red" ((Quiet 'backup md') -eq 0 -and (FromNew) -and ((& $G -q --json status | ConvertFrom-Json).plans | Where-Object { $_.plan.name -eq 'md' }).health -eq 'damaged')
  }
}
# A backup folder that is not there, or that shows no points in time, is never cleaned up. (Taking the right to read away does nothing to an administrator.)
$O = "$T\ro"; New-Item -ItemType Directory -Force "$O\s" | Out-Null; $sf = "$env:GBACKUP_HOME\state\roa.json"
$null = Quiet "plan add roa -s `"$O\s`" --to `"$O\r`""
1..2 | ForEach-Object { $b = New-Object byte[] 1500000; $rng.GetBytes($b); [IO.File]::WriteAllBytes("$O\s\f$_", $b); $null = Quiet 'backup roa' }
function Due { $t = [IO.File]::ReadAllText($sf) -replace '"last_cleanup_unix":\s*\d+', '"last_cleanup_unix": null'; [IO.File]::WriteAllText($sf, $t) }
$stopped = 0
foreach ($part in 'snapshots','index','data') { Due; Rename-Item "$O\r\$part" "away-$part"; if ((Quiet 'cleanup roa') -ne 0 -and -not (Test-Path "$O\r\$part")) { $stopped++ }; Remove-Item "$O\r\$part" -Recurse -Force -ErrorAction SilentlyContinue; Rename-Item "$O\r\away-$part" $part }
Due; Rename-Item "$O\r\snapshots" 'aside'; New-Item -ItemType Directory "$O\r\snapshots" | Out-Null; if ((Quiet 'cleanup roa') -ne 0) { $stopped++ }
Remove-Item "$O\r\snapshots" -Recurse -Force; Rename-Item "$O\r\aside" 'snapshots'; Due; $null = Quiet 'cleanup roa'
Check 'a backup folder that is not there, or empty, for a moment is not cleaned up' ($stopped -eq 4)
Check 'and nothing of it is lost' ((Quiet 'check roa --full') -eq 0 -and (& $G -q --json snapshots roa | ConvertFrom-Json).snapshots.Count -eq 2 -and (Quiet "restore roa --to `"$O\o`"") -eq 0 -and (Same "$O\s" "$O\o"))
Remove-Item $T -Recurse -Force -ErrorAction SilentlyContinue
if ($fail -eq 0) { 'ALL PASSED' } else { "$fail FAILED"; exit 1 }
