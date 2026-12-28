# Installs the app, opens it twice, checks its two windows, closes it and uninstalls it. For CI: it deletes the app's data.
param([Parameter(Mandatory)][string]$Installer, [switch]$Demo)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Only for CI: it deletes the data of the app.' }

$app = "$env:LOCALAPPDATA\vibeHarness\vibeharness.exe"
$browser = "$env:LOCALAPPDATA\com.vibeharness.desktop"
# The demo keeps its data apart.
$data = if ($Demo) { "$browser\demo" } else { $browser }
$database = "$data\vibeharness.db"

Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Window {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint relation);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect inside);
    [DllImport("user32.dll")] public static extern int MapWindowPoints(IntPtr from, IntPtr to, ref Rect points, uint count);
}
'@

function Get-Browsers {
    # The browser processes of the app, without their children.
    Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" |
        Where-Object { $_.CommandLine -like '*com.vibeharness.desktop*' -and $_.CommandLine -notlike '*--type=*' }
}
function Assert($condition, $message) {
    if (-not $condition) {
        # The log holds no private data. The second list shows what was only late.
        Get-Content "$data\logs\app.log" -Tail 20 -ErrorAction Ignore | Out-Host
        Get-ChildItem $data -ErrorAction Ignore | Out-Host
        Get-ChildItem "$browser\EBWebView" -ErrorAction Ignore | Out-Host
        Get-Browsers | ForEach-Object { Write-Host $_.ProcessId $_.CommandLine }
        Start-Sleep 5
        Get-ChildItem $data -ErrorAction Ignore | Out-Host
        throw "FAILED: $message"
    }
    Write-Host "ok: $message"
}
function Wait-Until($seconds, $condition) {
    for ($i = 0; $i -lt $seconds * 2 -and -not (& $condition); $i++) { Start-Sleep -Milliseconds 500 }
    & $condition
}

# The taskbar must not cover the buttons at the bottom.
function Assert-Visible($window, $name) {
    Add-Type -AssemblyName System.Windows.Forms
    $free = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $page = New-Object Window+Rect
    $null = [Window]::GetClientRect($window, [ref]$page)
    $null = [Window]::MapWindowPoints($window, [IntPtr]::Zero, [ref]$page, 2)
    $fits = $page.Left -ge $free.Left -and $page.Top -ge $free.Top -and $page.Right -le $free.Right -and $page.Bottom -le $free.Bottom
    Assert $fits "$name is whole on the screen ($($page.Left),$($page.Top) to $($page.Right),$($page.Bottom); free: $free)"
}
function Close-Protected {
    $window = [Window]::FindWindow([NullString]::Value, 'vibeHarness: ventana protegida')
    $null = [Window]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    Assert (Wait-Until 15 { -not (Get-ChildItem "$data\protected" -ErrorAction Ignore) }) 'the protected profile is deleted'
}

$setup = Start-Process $Installer '/S' -PassThru -Wait
Assert ($setup.ExitCode -eq 0) 'the installer ends without errors'
Assert (Test-Path $app) 'the app is installed for the current user'

$first = Start-Process $app -PassThru
Start-Sleep 10
$first.Refresh()
Assert (-not $first.HasExited) 'the app keeps running'
Assert ($first.MainWindowTitle -eq 'vibeHarness') "the main window is open (title: '$($first.MainWindowTitle)')"
Assert-Visible $first.MainWindowHandle 'the main window'
Assert (Test-Path $database) 'the database exists'
Assert (Test-Path "$data\logs\app.log") 'the technical log exists'
# Until then another copy waits to be heard, and its request comes late.
$opened = { Select-String 'window_opened' "$data\logs\app.log" -Quiet }
Assert (Wait-Until 60 $opened) 'the app finishes opening'

$copies = { @(Get-ChildItem "$data\backups\*-daily.vhb" -ErrorAction Ignore) }
Assert (Wait-Until 30 { (& $copies).Count -eq 1 }) 'the copy of the day is made'
$magic = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((& $copies)[0].FullName), 0, 8)
Assert ($magic -eq 'VHBACKUP') 'the copy is encrypted'

$null = [Window]::ShowWindow($first.MainWindowHandle, 6)
Assert (Wait-Until 5 { [Window]::IsIconic($first.MainWindowHandle) }) 'the window is minimized'
$second = Start-Process $app -PassThru
Assert ($second.WaitForExit(10000)) 'a second copy ends by itself'
Assert ($second.ExitCode -eq 0) 'the second copy ends without errors'
Assert (Wait-Until 5 { -not [Window]::IsIconic($first.MainWindowHandle) }) 'the window of the first copy is shown again'
Assert (@(Get-Process vibeharness).Count -eq 1) 'only one process stays'

$null = $first.CloseMainWindow()
Assert ($first.WaitForExit(15000)) 'closing the window ends the app'
Assert ($first.ExitCode -eq 0) 'the app ends without errors'
Assert (-not (Test-Path "$database-wal")) 'the database was closed cleanly'

# A new start would share the old browser, and its options.
Assert (Wait-Until 30 { -not (Get-Browsers) }) 'the browser ends too'
# CI runs as administrator, and there WebView2 only takes options from this place.
$options = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
$null = New-Item $options -Force
$null = New-ItemProperty $options -Name 'vibeharness.exe' -Value '--remote-debugging-port=0'
$third = Start-Process $app -PassThru
node "$PSScriptRoot\inspect-app.mjs" $browser $data
Assert ($LASTEXITCODE -eq 0) 'each window does only what it can'
$offline = @(Get-Browsers | Where-Object { $_.CommandLine -like '*MAP `* ~NOTFOUND*' })
Assert ($offline.Count -eq 2) 'the browsers of both windows have no network'
node "$PSScriptRoot\attack-app.mjs" $browser $data "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
Assert ($LASTEXITCODE -eq 0) 'code injected in the main window achieves nothing'
$protected = [Window]::FindWindow([NullString]::Value, 'vibeHarness: ventana protegida')
Assert ($protected -ne [IntPtr]::Zero) 'the protected window has its fixed title'
Assert-Visible $protected 'the protected window'
$owner = [Window]::GetWindow($protected, 4)
Assert ($owner -eq [Window]::FindWindow([NullString]::Value, 'vibeHarness')) 'the main window owns the protected one'
Close-Protected
Assert (-not $third.HasExited) 'closing the protected window keeps the app open'

node "$PSScriptRoot\keep-app.mjs" save $browser $data
Assert ($LASTEXITCODE -eq 0) 'a key is saved'
Close-Protected

node "$PSScriptRoot\inspect-app.mjs" $browser $data
Assert ($LASTEXITCODE -eq 0) 'the protected window opens again'
$null = [Window]::PostMessage($owner, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
Assert ($third.WaitForExit(15000)) 'closing the main window also closes the protected one and ends the app'
$fourth = Start-Process $app -PassThru
Assert (Wait-Until 15 { -not (Get-ChildItem "$data\protected" -ErrorAction Ignore) }) 'the next start deletes the old profile'
Assert (Wait-Until 15 { $fourth.Refresh(); $fourth.MainWindowTitle -eq 'vibeHarness' }) 'the app opens again'
node "$PSScriptRoot\keep-app.mjs" check $browser $data
Assert ($LASTEXITCODE -eq 0) 'the key is still there after closing the app'
Close-Protected
$null = $fourth.CloseMainWindow()
Assert ($fourth.WaitForExit(15000)) 'the app ends'

if ($Demo) {
    # Only the demo has a model without a key or cost.
    $shown = "$env:RUNNER_TEMP\shown.txt"
    function Use-Chat($step) {
        node "$PSScriptRoot\chat-app.mjs" $step $browser $data $shown
        Assert ($LASTEXITCODE -eq 0) "the conversations: $step"
    }
    Assert (Wait-Until 30 { -not (Get-Browsers) }) 'the browser ends before the conversations'
    $chat = Start-Process $app -PassThru
    Use-Chat 'write'
    Stop-Process $chat -Force
    Assert (Wait-Until 30 { -not (Get-Browsers) }) 'the browser ends with a killed app'
    $chat = Start-Process $app -PassThru
    Use-Chat 'after the kill'
    $null = $chat.CloseMainWindow()
    Assert ($chat.WaitForExit(15000)) 'the app ends in the middle of a reply'
    Assert ($chat.ExitCode -eq 0) 'it ends without errors'
    Assert (Wait-Until 30 { -not (Get-Browsers) }) 'its browser ends too'
    $chat = Start-Process $app -PassThru
    Use-Chat 'after quitting'
    foreach ($step in 'the limit', 'false origin', 'many at once', 'network from a reply') { Use-Chat $step }
    foreach ($step in 'a forged quote', 'a full queue', 'asking to delete') { Use-Chat $step }
    $question = { [Window]::FindWindow([NullString]::Value, 'vibeHarness: borrar una conversación') }
    Assert (Wait-Until 15 { (& $question) -ne [IntPtr]::Zero }) 'the core asks before it deletes'
    $null = [Window]::PostMessage((& $question), 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    Assert (Wait-Until 15 { (& $question) -eq [IntPtr]::Zero }) 'the question is closed'
    Use-Chat 'after the no'
    $null = $chat.CloseMainWindow()
    Assert ($chat.WaitForExit(15000)) 'the app ends after the conversations'
}
Remove-ItemProperty $options -Name 'vibeharness.exe'

Start-Process "$env:LOCALAPPDATA\vibeHarness\uninstall.exe" '/S' -Wait
Assert (Wait-Until 30 { -not (Test-Path $app) }) 'the app is uninstalled'
Assert (Test-Path $database) 'the data is kept'
Remove-Item -Recurse $browser
