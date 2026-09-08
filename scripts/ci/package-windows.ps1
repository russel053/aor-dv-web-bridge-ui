param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$TrayBinary,
    [Parameter(Mandatory = $true)][string]$PackageName
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$Dist = Join-Path $Root "dist"
$Stage = Join-Path $Dist $PackageName
$Archive = Join-Path $Dist "$PackageName.zip"

if (!(Test-Path $Binary)) { throw "Binary not found: $Binary" }
if (!(Test-Path $TrayBinary)) { throw "Tray binary not found: $TrayBinary" }

Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
Remove-Item -Force $Archive -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $Stage "windows") | Out-Null

Copy-Item $Binary (Join-Path $Stage "aor-dv-web-bridge.exe")
Copy-Item $TrayBinary (Join-Path $Stage "aor-dv-web-bridge-tray.exe")
Copy-Item (Join-Path $Root "config.windows.toml.example") (Join-Path $Stage "config.toml")
Copy-Item (Join-Path $Root "README.md") $Stage
Copy-Item (Join-Path $Root "LICENSE") $Stage
Copy-Item (Join-Path $Root "windows\install-service.ps1") (Join-Path $Stage "windows")
Copy-Item (Join-Path $Root "windows\start-tray.ps1") (Join-Path $Stage "windows")
Copy-Item (Join-Path $Root "windows\uninstall-service.ps1") (Join-Path $Stage "windows")

@"
AOR DV Web Bridge 0.12.0
Package: $PackageName
Platform: Windows x86_64

Includes the Windows Service backend and the system-tray controller.
"@ | Set-Content -Encoding UTF8 (Join-Path $Stage "PLATFORM.txt")

Compress-Archive -Path $Stage -DestinationPath $Archive -CompressionLevel Optimal
Write-Output $Archive
