param(
    [string]$InstallDir = "$env:ProgramFiles\AOR DV Web Bridge"
)
$tray = Join-Path $InstallDir "aor-dv-web-bridge-tray.exe"
if (-not (Test-Path $tray)) { throw "Tray binary not found: $tray" }
Start-Process $tray
