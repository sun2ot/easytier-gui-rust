$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$projectRoot = Split-Path -Parent $PSScriptRoot
$guiPath = Join-Path $projectRoot 'upstream\easytier-gui'
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'reference.vite.config.ts') -Destination (Join-Path $guiPath 'reference.vite.config.ts') -Force
Push-Location $guiPath
try {
    node node_modules/vite/bin/vite.js --config reference.vite.config.ts --host 127.0.0.1
    if ($LASTEXITCODE -ne 0) { throw "Reference Vite exited with $LASTEXITCODE" }
} finally {
    Pop-Location
}
