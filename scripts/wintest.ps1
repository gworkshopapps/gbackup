# End-to-end test of the gbackup CLI on Windows. Uses only a temp folder; no keychain.
$ErrorActionPreference = 'Stop'
$G = Join-Path $PSScriptRoot '..\target\release\gbackup.exe'
$T = Join-Path $env:TEMP ("gbackup-test-" + [guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory -Force "$T\src\sub","$T\src\node_modules" | Out-Null
$env:GBACKUP_HOME = "$T\home"; $env:GBACKUP_PASSWORD = 'test-pass-123'; $env:GBACKUP_NO_KEYCHAIN = '1'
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
Check 'resume sent only the missing part' ($added -lt 450MB -and $added -gt 0)
& $G -q restore big --to "$T\bigout" | Out-Null
Check 'resumed backup restores identical' (-not (Compare-Object (Hashes "$T\big") (Hashes "$T\bigout")))
& $G -q check big --full | Out-Null; Check 'resumed backup verifies' ($LASTEXITCODE -eq 0)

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

Remove-Item $T -Recurse -Force -ErrorAction SilentlyContinue
if ($fail -eq 0) { 'ALL PASSED' } else { "$fail FAILED"; exit 1 }
