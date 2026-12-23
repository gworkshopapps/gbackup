# Tests the Windows installer: over an unzipped copy, over itself while running, updating itself, and uninstalling.
#   powershell -ExecutionPolicy Bypass -File installtest.ps1 <setup.exe> <portable .zip of an earlier or the same version>
# Run it as the person who is logged in, on a PC without GBackup: it uses the real install folder, start-up entry, daily
# check and credential store (one password, named installtest), and takes all of it away again.
# With GBACKUP_UPDATE_URL set to a signed test release, and GBACKUP_TEST_NEWER to its version, GBackup's own update is tried too.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Zip)
$ErrorActionPreference = 'Stop'
$I = "$env:LOCALAPPDATA\Programs\GBackup"; $Task = 'GBackup daily check'
$Run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; $Un = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GBackup'
$Menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\GBackup.lnk"; $Desk = [Environment]::GetFolderPath('Desktop') + '\GBackup.lnk'
function RunEntry { (Get-ItemProperty $Run).GBackup }
function TaskExe { $t = Get-ScheduledTask -TaskName $Task -ErrorAction SilentlyContinue; if ($t) { $t.Actions[0].Execute } }
if ((Test-Path $I) -or (Test-Path "$env:APPDATA\gworkshop\gbackup") -or (RunEntry) -or (TaskExe)) { 'GBackup is in use on this PC, so nothing was tested'; exit 1 }
$fail = 0
function Check($name, $ok) { if ($ok) { "PASS  $name" } else { "FAIL  $name"; $script:fail++ } }
function Install { (Start-Process $Setup '/S' -Wait -PassThru).ExitCode }
# The uninstaller goes on from a copy of itself, so its end is seen by what it leaves.
function Uninstall { Start-Process "$I\uninstall.exe" '/S' -Wait; foreach ($n in 1..60) { if (-not (Test-Path $I)) { break }; Start-Sleep -Milliseconds 500 }; Start-Sleep 1 }
function AppOpen($exe) { & $exe setup open; $LASTEXITCODE -eq 1 }
function OpenApp($exe) { $p = Start-Process $exe '--hidden' -PassThru; foreach ($n in 1..40) { if (AppOpen $G) { break }; Start-Sleep -Milliseconds 500 }; $p }
function CloseApp($p) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
function Points { (& $G -q --json snapshots installtest | ConvertFrom-Json).snapshots.Count }

$T = Join-Path $env:TEMP ('gbackup install test ' + [guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory "$T\src","$T\zip" | Out-Null
$env:GBACKUP_HOME = "$T\home"; $env:GBACKUP_NO_REPORTS = '1'; $env:GBACKUP_REPORT_URL = 'http://127.0.0.1:9/api/error'
if (-not $env:GBACKUP_UPDATE_URL) { $env:GBACKUP_NO_UPDATE_CHECK = '1' }
$app = $null
try {
    # An unzipped copy with a scheduled backup, a saved password, starting at login and the daily check.
    Expand-Archive $Zip "$T\zip"; $Z = "$T\zip\gbackup.exe"
    Set-Content "$T\src\a.txt" 'one'
    'test-pass-123' | & $Z plan add installtest -s "$T\src" --to "$T\repo" --schedule daily@12:00 --password-stdin | Out-Null
    & $Z -q backup installtest | Out-Null; Check 'the unzipped copy backs up with its saved password' ($LASTEXITCODE -eq 0)
    & $Z autostart on | Out-Null; & $Z daily-check on | Out-Null
    Check 'it starts at login and has the daily check' ((RunEntry) -like '*zip\GBackup-App.exe*' -and (TaskExe) -like '*zip\GBackup-App.exe*')
    $config = (Get-FileHash "$T\home\config.toml").Hash

    Check 'the setup runs silently' ((Install) -eq 0)
    $G = "$I\gbackup.exe"
    Check 'the programs are in place' ((Test-Path "$I\GBackup-App.exe") -and (Test-Path "$I\uninstall.exe") -and -not (Get-ChildItem $I -Filter *.new))
    $v = (& $G --version).Split(' ')[-1]; $e = Get-ItemProperty $Un
    Check 'Windows lists it, with its version' ($e.DisplayName -eq 'GBackup' -and $e.DisplayVersion -eq $v)
    $sh = New-Object -ComObject WScript.Shell
    Check 'Start menu and desktop open it' ($sh.CreateShortcut($Menu).TargetPath -eq "$I\GBackup-App.exe" -and (Test-Path $Desk) -and $sh.CreateShortcut($Desk).TargetPath -eq "$I\GBackup-App.exe")
    Check 'the program has its icon and name' ((Get-Item "$I\GBackup-App.exe").VersionInfo.ProductName -eq 'GBackup')
    Check 'starting at login moved to it' ((RunEntry) -eq "`"$I\GBackup-App.exe`" --hidden")
    Check 'the daily check moved to it' ((TaskExe).Trim('"') -eq "$I\GBackup-App.exe")
    Check 'the settings are untouched' ((Get-FileHash "$T\home\config.toml").Hash -eq $config)
    Set-Content "$T\src\a.txt" 'two'; & $G -q backup installtest | Out-Null
    Check 'it backs up into the same history with the saved password' ($LASTEXITCODE -eq 0 -and (Points) -eq 2)

    # Over itself, with the app open and a backup running.
    $app = OpenApp "$I\GBackup-App.exe"; Check 'the app opens as its icon' (AppOpen $G)
    Start-ScheduledTask -TaskName $Task; Start-Sleep 5
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    1..12 | ForEach-Object { $b = New-Object byte[] 50000000; $rng.GetBytes($b); [IO.File]::WriteAllBytes("$T\src\b$_.bin", $b) }
    $b = Start-Process $G '-q','backup','installtest' -PassThru -WindowStyle Hidden; $null = $b.Handle; Start-Sleep -Milliseconds 700
    $during = -not $b.HasExited; $code = Install; $still = -not $app.HasExited; $b.WaitForExit()
    Check 'installing again while a backup runs works' ($during -and $code -eq 0)
    Check 'the open app and the backup were left alone' ($still -and $b.ExitCode -eq 0 -and (Points) -eq 3)
    Remove-Item $Desk; $null = Install; Check 'a desktop shortcut taken away stays away' (-not (Test-Path $Desk))

    # Uninstalling waits for an open app.
    Start-Process "$I\uninstall.exe" '/S' -Wait; Start-Sleep 4
    Check 'nothing is removed while GBackup is open' ((Test-Path "$I\GBackup-App.exe") -and (Test-Path $Un) -and (RunEntry) -and (TaskExe))
    CloseApp $app; $app = $null
    Get-CimInstance Win32_Process -Filter "Name='GBackup-App.exe'" | Where-Object { $_.ExecutablePath -like "$I\*" } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }; Start-Sleep 1

    if ($env:GBACKUP_UPDATE_URL) {
        & $G update | Out-Null; Check 'GBackup updates itself where it is installed' ($LASTEXITCODE -eq 0)
        Check 'Windows lists the new version' ((Get-ItemProperty $Un).DisplayVersion -eq $env:GBACKUP_TEST_NEWER)
        & $G -q backup installtest | Out-Null; Check 'and backs up afterwards' ($LASTEXITCODE -eq 0)
        & $Z update | Out-Null; Check 'the unzipped copy updates itself too' ($LASTEXITCODE -eq 0 -and (Get-FileHash $Z).Hash -eq (Get-FileHash $G).Hash)
    }

    Uninstall
    Check 'uninstalled: program, shortcuts and entry are gone' (-not (Test-Path $I) -and -not (Test-Path $Menu) -and -not (Test-Path $Desk) -and -not (Test-Path $Un))
    Check 'uninstalled: nothing starts it any more' (-not (RunEntry) -and -not (TaskExe))
    Check 'uninstalled: the settings are untouched' ((Get-FileHash "$T\home\config.toml").Hash -eq $config)
    & $Z -q check installtest | Out-Null; Check 'uninstalled: the backup and its saved password are still there' ($LASTEXITCODE -eq 0)

    $null = Install
    Check 'installed again: starts at login and checks daily as before' ((RunEntry) -eq "`"$I\GBackup-App.exe`" --hidden" -and (TaskExe).Trim('"') -eq "$I\GBackup-App.exe")
    & $G -q backup installtest | Out-Null; Check 'installed again: backs up as before' ($LASTEXITCODE -eq 0)

    # A copy elsewhere that starts at login keeps doing so.
    Set-ItemProperty $Run GBackup "`"$T\zip\GBackup-App.exe`" --hidden"; Uninstall
    Check 'another copy still starts at login' ((RunEntry) -like '*zip\GBackup-App.exe*')
} catch { "FAIL  stopped by: $_"; $fail++ }
finally {
    $ErrorActionPreference = 'SilentlyContinue'
    if ($app) { Stop-Process -Id $app.Id -Force }
    if (Test-Path "$I\uninstall.exe") { Uninstall }
    & "$T\zip\gbackup.exe" plan remove installtest --forget-password | Out-Null
    Remove-ItemProperty $Run GBackup; Unregister-ScheduledTask -TaskName $Task -Confirm:$false; Remove-Item 'HKCU:\Software\GBackup' -Recurse
    Remove-Item $Desk, $Menu; Remove-Item $T -Recurse -Force
}
if ($fail -eq 0) { 'ALL PASSED' } else { "$fail FAILED"; exit 1 }
