# Installs the app, opens it twice, closes it and uninstalls it. For CI: it deletes the app's data.
param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Only for CI: it deletes the data of the app.' }

$app = "$env:LOCALAPPDATA\vibeHarness\vibeharness.exe"
$database = "$env:LOCALAPPDATA\com.vibeharness.desktop\vibeharness.db"

Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Window {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
}
'@

function Assert($condition, $message) {
    if (-not $condition) { throw "FAILED: $message" }
    Write-Host "ok: $message"
}
function Wait-Until($seconds, $condition) {
    for ($i = 0; $i -lt $seconds * 2 -and -not (& $condition); $i++) { Start-Sleep -Milliseconds 500 }
    & $condition
}

$setup = Start-Process $Installer '/S' -PassThru -Wait
Assert ($setup.ExitCode -eq 0) 'the installer ends without errors'
Assert (Test-Path $app) 'the app is installed for the current user'

$first = Start-Process $app -PassThru
Start-Sleep 10
$first.Refresh()
Assert (-not $first.HasExited) 'the app keeps running'
Assert ($first.MainWindowTitle -eq 'vibeHarness') "the main window is open (title: '$($first.MainWindowTitle)')"
Assert (Test-Path $database) 'the database exists'
Assert (Test-Path "$(Split-Path $database)\logs\app.log") 'the technical log exists'

$null = [Window]::ShowWindow($first.MainWindowHandle, 6)
Assert (Wait-Until 5 { [Window]::IsIconic($first.MainWindowHandle) }) 'the window is minimized'
$second = Start-Process $app -PassThru
Assert ($second.WaitForExit(10000)) 'a second copy ends by itself'
Assert ($second.ExitCode -eq 0) 'the second copy ends without errors'
Assert (Wait-Until 5 { -not [Window]::IsIconic($first.MainWindowHandle) }) 'the window of the first copy is shown again'
Assert (@(Get-Process vibeharness).Count -eq 1) 'only one process stays'

$null = $first.CloseMainWindow()
Assert ($first.WaitForExit(15000)) 'closing the window ends the app'
Assert (-not (Test-Path "$database-wal")) 'the database was closed cleanly'

Start-Process "$env:LOCALAPPDATA\vibeHarness\uninstall.exe" '/S' -Wait
Assert (Wait-Until 30 { -not (Test-Path $app) }) 'the app is uninstalled'
Assert (Test-Path $database) 'the data is kept'
Remove-Item -Recurse (Split-Path $database)
