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

Remove-Item $T -Recurse -Force -ErrorAction SilentlyContinue
if ($fail -eq 0) { 'ALL PASSED' } else { "$fail FAILED"; exit 1 }
