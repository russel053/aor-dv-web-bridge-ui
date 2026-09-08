param(
    [string]$InstallDir = "$env:ProgramFiles\AOR DV Web Bridge"
)

$ErrorActionPreference = "Stop"
$exe = Join-Path $InstallDir "aor-dv-web-bridge.exe"
if (Test-Path $exe) {
    & $exe uninstall-service
}
$startup = [Environment]::GetFolderPath('Startup')
$shortcutPath = Join-Path $startup "AOR DV Web Bridge Tray.lnk"
if (Test-Path $shortcutPath) {
    Remove-Item $shortcutPath -Force
}
Write-Host "Windows service and tray startup shortcut removed."
