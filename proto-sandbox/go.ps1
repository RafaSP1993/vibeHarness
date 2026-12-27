whoami /groups | Select-String 'S-1-5-32-544|S-1-16'
$env:O = 'mxc'; $env:MAXMS = '25000'; $env:WHAT = 'mini'
foreach ($m in 'desktop', 'winsta') { foreach ($d in '', 'nothing', 'logon') { $env:DROP = $d; "### $m drop=$d"; pwsh -NoProfile -File desk.ps1 $m } }
$env:DROP = 'logon'; $env:WHAT = 'screen'; $env:MAXMS = '60000'; '### screen'; pwsh -NoProfile -File desk.ps1 winsta
