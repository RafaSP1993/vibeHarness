# With -Earlier, the installer of another demo: writes with that one and updates it. Without it:
# installs the app, opens it twice, checks its two windows, closes it and uninstalls it. For CI: it deletes the app's data.
param([Parameter(Mandatory)][string]$Installer, [switch]$Demo, [string]$Earlier)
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
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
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
function Find-Window($title) { [Window]::FindWindow([NullString]::Value, $title) }
function Post($window, $message, $value = 0, $more = 0) {
    $null = [Window]::PostMessage($window, $message, [IntPtr]$value, [IntPtr]$more)
}
# A click on the icon next to the clock. The number is the message that the icon receives from Windows.
function Click-Icon($button) {
    $icon = [Window]::FindWindow('tray_icon_app', [NullString]::Value)
    Assert ($icon -ne [IntPtr]::Zero) 'the icon next to the clock is there'
    Post $icon 6002 0 $button
}
# Chooses the last entry of the menu of the icon, with the keyboard.
function Choose-Quit {
    Click-Icon 0x205
    $menu = { [Window]::FindWindow('#32768', [NullString]::Value) }
    Assert (Wait-Until 5 { (& $menu) -ne [IntPtr]::Zero }) 'the icon has a menu'
    foreach ($key in 0x26, 0x0D) { Post (& $menu) 0x100 $key; Start-Sleep -Milliseconds 300 }
}
function Quit-App($process, $message) {
    Choose-Quit
    Assert ($process.WaitForExit(15000)) $message
    Assert ($process.ExitCode -eq 0) 'the app ends without errors'
    Assert (-not (Test-Path "$database-wal")) 'the database was closed cleanly'
}
# Closing the main window only hides it.
function Close-Main($process) {
    $window = Find-Window 'vibeHarness'
    Post $window 0x10
    Assert (Wait-Until 10 { -not [Window]::IsWindowVisible($window) }) 'closing the main window hides it'
    Start-Sleep 2
    Assert (-not $process.HasExited) 'the app goes on with the window closed'
}
function Show-Memory($name) {
    $ids = @((Get-Process vibeharness).Id)
    $all = Get-CimInstance Win32_Process
    # The browser has children of its own.
    for ($i = 0; $i -lt 4; $i++) { $ids += ($all | Where-Object { $ids -contains $_.ParentProcessId }).ProcessId }
    $sizes = Get-Process -Id ($ids | Select-Object -Unique) -ErrorAction Ignore
    Write-Host ("memory, {0}: {1:N0} MB in {2} processes" -f $name, (($sizes | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB), $sizes.Count)
}
function Close-Protected {
    Post (Find-Window 'vibeHarness: ventana protegida') 0x10
    Assert (Wait-Until 15 { -not (Get-ChildItem "$data\protected" -ErrorAction Ignore) }) 'the protected profile is deleted'
}

function Install($file) {
    $setup = Start-Process $file '/S' -PassThru -Wait
    Assert ($setup.ExitCode -eq 0) 'the installer ends without errors'
}
# CI runs as administrator, and there WebView2 only takes options from this place.
$options = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
function Open-Port {
    $null = New-Item $options -Force
    $null = New-ItemProperty $options -Name 'vibeharness.exe' -Value '--remote-debugging-port=0'
}
function Use-Daily($step) {
    node "$PSScriptRoot\daily-app.mjs" $step $browser $data "$env:RUNNER_TEMP\shown.txt"
    Assert ($LASTEXITCODE -eq 0) "the daily use: $step"
}

if ($Earlier) {
    Assert (-not (Test-Path $browser)) 'there is no data of another test'
    Open-Port
    Install $Earlier
    $old = (Get-FileHash $app).Hash
    $process = Start-Process $app -PassThru
    foreach ($step in 'projects', 'before the update') { Use-Daily $step }
    Quit-App $process 'the earlier version ends'
    Assert (Wait-Until 30 { -not (Get-Browsers) }) 'its browser ends too'
    Install $Installer
    Assert ((Get-FileHash $app).Hash -ne $old) 'the app is another one'
    $process = Start-Process $app -PassThru
    Use-Daily 'after the update'
    Quit-App $process 'the updated version ends'
    Remove-ItemProperty $options -Name 'vibeharness.exe'
    return
}

Install $Installer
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

$shortcut = Get-StartApps | Where-Object Name -eq 'vibeHarness'
Assert ($shortcut.AppID -eq 'com.vibeharness.desktop') "Windows knows the app for its notifications ('$($shortcut.AppID)')"
Show-Memory 'window open'
$main = $first.MainWindowHandle
Close-Main $first
$notices = { @(Select-String 'notice_shown' "$data\logs\app.log").Count }
Assert (Wait-Until 5 { (& $notices) -eq 1 }) 'the first time, a notification says that the app is open'
Start-Sleep 5
Show-Memory 'window closed'
Click-Icon 0x202
Assert (Wait-Until 5 { [Window]::IsWindowVisible($main) }) 'a click on the icon shows the window'
Close-Main $first
$second = Start-Process $app -PassThru
Assert ($second.WaitForExit(10000)) 'a second copy ends by itself with the window closed'
Assert (Wait-Until 5 { [Window]::IsWindowVisible($main) }) 'a second copy shows the window'
Assert ((& $notices) -eq 1) 'the notification comes only once'
Close-Main $first
Quit-App $first 'the menu of the icon ends the app'

# A new start would share the old browser, and its options.
Assert (Wait-Until 30 { -not (Get-Browsers) }) 'the browser ends too'
Open-Port
$third = Start-Process $app -PassThru
node "$PSScriptRoot\inspect-app.mjs" $browser $data
Assert ($LASTEXITCODE -eq 0) 'each window does only what it can'
$offline = @(Get-Browsers | Where-Object { $_.CommandLine -like '*MAP `* ~NOTFOUND*' })
Assert ($offline.Count -eq 2) 'the browsers of both windows have no network'
node "$PSScriptRoot\attack-app.mjs" $browser $data "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
Assert ($LASTEXITCODE -eq 0) 'code injected in the main window achieves nothing'
$protected = Find-Window 'vibeHarness: ventana protegida'
Assert ($protected -ne [IntPtr]::Zero) 'the protected window has its fixed title'
Assert-Visible $protected 'the protected window'
$owner = [Window]::GetWindow($protected, 4)
Assert ($owner -eq (Find-Window 'vibeHarness')) 'the main window owns the protected one'
Close-Protected
Assert (-not $third.HasExited) 'closing the protected window keeps the app open'

node "$PSScriptRoot\keep-app.mjs" save $browser $data
Assert ($LASTEXITCODE -eq 0) 'a key is saved'
Close-Protected

node "$PSScriptRoot\inspect-app.mjs" $browser $data
Assert ($LASTEXITCODE -eq 0) 'the protected window opens again'
Quit-App $third 'the app ends with its two windows open'
$fourth = Start-Process $app -PassThru
Assert (Wait-Until 15 { -not (Get-ChildItem "$data\protected" -ErrorAction Ignore) }) 'the next start deletes the old profile'
Assert (Wait-Until 15 { $fourth.Refresh(); $fourth.MainWindowTitle -eq 'vibeHarness' }) 'the app opens again'
node "$PSScriptRoot\keep-app.mjs" check $browser $data
Assert ($LASTEXITCODE -eq 0) 'the key is still there after closing the app'
Close-Main $fourth
Assert (Wait-Until 10 { (Find-Window 'vibeHarness: ventana protegida') -eq [IntPtr]::Zero }) 'closing the main window also closes the protected one'
Quit-App $fourth 'the app ends'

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
    $leaving = { Find-Window 'vibeHarness: salir' }
    Choose-Quit
    Assert (Wait-Until 10 { (& $leaving) -ne [IntPtr]::Zero }) 'the app asks before it ends in the middle of a reply'
    Post (& $leaving) 0x10
    Assert (Wait-Until 10 { (& $leaving) -eq [IntPtr]::Zero }) 'the question is closed'
    # After a no, there is a pause.
    Start-Sleep 4
    Assert (-not $chat.HasExited) 'the app goes on after a no'
    Choose-Quit
    Assert (Wait-Until 10 { (& $leaving) -ne [IntPtr]::Zero }) 'the app asks again'
    # An answer that comes too soon does not count. The second button is the yes.
    Start-Sleep 2
    Post (& $leaving) 0x466 1001
    Assert ($chat.WaitForExit(15000)) 'the app ends in the middle of a reply'
    Assert ($chat.ExitCode -eq 0) 'it ends without errors'
    Assert (Wait-Until 30 { -not (Get-Browsers) }) 'its browser ends too'
    $chat = Start-Process $app -PassThru
    Use-Chat 'after quitting'
    Use-Chat 'write'
    $before = & $notices
    Close-Main $chat
    Assert (Wait-Until 60 { (& $notices) -gt $before }) 'a notification says that the reply ended with the window closed'
    Click-Icon 0x202
    Use-Chat 'after the closed window'
    foreach ($step in 'the limit', 'false origin', 'many at once', 'network from a reply') { Use-Chat $step }
    foreach ($step in 'a forged quote', 'a full queue', 'asking to delete') { Use-Chat $step }
    $question = { Find-Window 'vibeHarness: borrar una conversación' }
    Assert (Wait-Until 15 { (& $question) -ne [IntPtr]::Zero }) 'the core asks before it deletes'
    Post (& $question) 0x10
    Assert (Wait-Until 15 { (& $question) -eq [IntPtr]::Zero }) 'the question is closed'
    Use-Chat 'after the no'
    foreach ($step in 'projects', 'messages that wait') { Use-Daily $step }
    Stop-Process $chat -Force
    Assert (Wait-Until 30 { -not (Get-Browsers) }) 'the browser ends with a killed app'
    $chat = Start-Process $app -PassThru
    foreach ($step in 'held messages', 'copy') { Use-Daily $step }
    Close-Protected
    Use-Daily 'asking to restore'
    $question = { Find-Window 'vibeHarness: restaurar una copia' }
    Assert (Wait-Until 15 { (& $question) -ne [IntPtr]::Zero }) 'the core asks before it restores'
    Start-Sleep 2
    Post (& $question) 0x466 1001
    Assert ($chat.WaitForExit(30000)) 'the app ends to restore'
    Assert (Wait-Until 30 { Get-Process vibeharness -ErrorAction Ignore }) 'the app starts again by itself'
    $chat = Get-Process vibeharness
    # Without it, the exit code cannot be read later.
    $null = $chat.Handle
    Use-Daily 'what there was'
    Use-Daily 'the five providers'
    Quit-App $chat 'the app ends after the conversations'
}
Remove-ItemProperty $options -Name 'vibeharness.exe'

Start-Process "$env:LOCALAPPDATA\vibeHarness\uninstall.exe" '/S' -Wait
Assert (Wait-Until 30 { -not (Test-Path $app) }) 'the app is uninstalled'
Assert (Test-Path $database) 'the data is kept'
Remove-Item -Recurse $browser
