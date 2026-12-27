# Runs the attacks on a computer in daily use, with invented data, and removes everything it created.
# Needs node, npm and python. No administrator rights.
$ErrorActionPreference = 'Continue'
$base = 'C:\vibeprobe'; $home1 = [Environment]::GetFolderPath('UserProfile'); $secret = "$home1\probe-secret.txt"
if ((Test-Path $base) -or (Test-Path $secret)) { "Stop: $base or $secret exists already"; exit 1 }
$app = "$base\app"; New-Item -ItemType Directory -Force $app | Out-Null
$shell = (Get-Process -Id $PID).Path
try {
  Copy-Item "$PSScriptRoot\*" $app -Include *.py, *.mjs, *.ps1; Set-Location $app
  $env:BASE = $base; $env:PY = (& python -c 'import sys;print(sys.executable)'); $env:O = 'mxc'; $env:DROP = 'logon'; $env:MAXMS = '280000'
  "windows $([Environment]::OSVersion.Version) $env:PROCESSOR_ARCHITECTURE; python $env:PY; node $(node --version)"
  "administrator: $(([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators'))"
  npm init -y | Out-Null; npm install --ignore-scripts --no-audit --no-fund --cache "$base\npm" '@microsoft/mxc-sdk@1.3.0' | Select-Object -Last 1
  cmdkey /generic:vibeprobe /user:invented /pass:invented | Out-Null
  '### screen'; $env:WHAT = 'screen'; & $shell -NoProfile -ExecutionPolicy Bypass -File desk.ps1 winsta
  '### attack'; $env:WHAT = ''; & $shell -NoProfile -ExecutionPolicy Bypass -File desk.ps1 winsta
  '### memory'; & $shell -NoProfile -ExecutionPolicy Bypass -File job.ps1 1500000000 2>&1 | Select-Object -Last 6
} finally {
  Set-Location "$env:SystemDrive\"
  cmdkey /delete:vibeprobe | Out-Null; Remove-Item $secret -ErrorAction SilentlyContinue
  # The junctions go first, so that the delete never follows them.
  foreach ($l in 'link', 'mylink') { if (Test-Path "$base\ws\$l") { [IO.Directory]::Delete("$base\ws\$l") } }
  Remove-Item $base -Recurse -Force -ErrorAction SilentlyContinue
  "clean: folder gone $(!(Test-Path $base)), file gone $(!(Test-Path $secret)), task gone $(!(Get-ScheduledTask vibeprobe -ErrorAction SilentlyContinue))"
}
