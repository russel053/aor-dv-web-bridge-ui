param(
    [string]$InstallDir = "$env:ProgramFiles\AOR DV Web Bridge",
    [string]$Config = "",
    [switch]$NoTrayStartup
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
$binary = Join-Path $projectRoot "target\release\aor-dv-web-bridge.exe"
$trayBinary = Join-Path $projectRoot "target\release\aor-dv-web-bridge-tray.exe"
if (-not (Test-Path $binary)) {
    throw "Release binary not found. Run: cargo build --release"
}
if (-not (Test-Path $trayBinary)) {
    throw "Tray binary not found. Run: cargo build --release"
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item $binary (Join-Path $InstallDir "aor-dv-web-bridge.exe") -Force
Copy-Item $trayBinary (Join-Path $InstallDir "aor-dv-web-bridge-tray.exe") -Force

if ($Config -eq "") {
    $Config = Join-Path $projectRoot "config.windows.toml.example"
}
Copy-Item $Config (Join-Path $InstallDir "config.toml") -Force

$installedExe = Join-Path $InstallDir "aor-dv-web-bridge.exe"
$installedConfig = Join-Path $InstallDir "config.toml"
& $installedExe install-service --config $installedConfig
sc.exe start AorDvWebBridge | Out-Null

if (-not $NoTrayStartup) {
    $startup = [Environment]::GetFolderPath('Startup')
    $shortcutPath = Join-Path $startup "AOR DV Web Bridge Tray.lnk"
    $ws = New-Object -ComObject WScript.Shell
    $shortcut = $ws.CreateShortcut($shortcutPath)
    $shortcut.TargetPath = Join-Path $InstallDir "aor-dv-web-bridge-tray.exe"
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.Description = "AOR DV Web Bridge system tray controller"
    $shortcut.Save()
    Start-Process (Join-Path $InstallDir "aor-dv-web-bridge-tray.exe")
}

Write-Host "Installed and started AOR DV Web Bridge."
Write-Host "Web UI: http://127.0.0.1:8080/"
Write-Host "Tray menu: Open Web UI / Start service / Restart service / Stop service / Exit tray"
