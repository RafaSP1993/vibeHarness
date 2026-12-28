$ErrorActionPreference = 'Stop'
$app = "$env:LOCALAPPDATA\vibeHarness\vibeharness.exe"
$browser = "$env:LOCALAPPDATA\com.vibeharness.desktop"
$data = "$browser\demo"
$shown = "$env:RUNNER_TEMP\shown.txt"
function Assert($c, $m) { if (-not $c) { Get-Content "$data\logs\app.log" -Tail 20 -ErrorAction Ignore | Out-Host; throw "FAILED: $m" }; Write-Host "ok: $m" }
$options = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
$null = New-Item $options -Force
$null = New-ItemProperty $options -Name 'vibeharness.exe' -Value '--remote-debugging-port=0'
$old = @(Get-ChildItem old -Recurse -Filter *-setup.exe)[0].FullName
$new = @(Get-ChildItem target/release/bundle/nsis/*-setup.exe)[0].FullName
Assert ((Start-Process $old '/S' -PassThru -Wait).ExitCode -eq 0) 'the version of milestone 2 is installed'
$first = Start-Process $app -PassThru
Start-Sleep 15
node old-scripts/chat-app.mjs 'write' $browser $data $shown
Assert ($LASTEXITCODE -eq 0) 'a conversation is written with it'
$first.Refresh()
$null = $first.CloseMainWindow()
Assert ($first.WaitForExit(20000)) 'it ends'
Start-Sleep 10
Assert (-not (Test-Path "$data\backups")) 'it made no copies'
Assert ((Start-Process $new '/S' -PassThru -Wait).ExitCode -eq 0) 'this version is installed over it'
$second = Start-Process $app -PassThru
Start-Sleep 20
Get-ChildItem "$data\backups" | Out-Host
Assert (@(Get-ChildItem "$data\backups\*-before-update.vhb").Count -eq 1) 'there is a copy from before the update'
node upgrade.mjs $browser $shown
Assert ($LASTEXITCODE -eq 0) 'the conversation is there'
Get-Content "$data\logs\app.log" | Out-Host
