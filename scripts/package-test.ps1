param(
    [string]$TestVersion = '2.7.1-test.3',
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$projectRoot = Split-Path -Parent $PSScriptRoot
$packageName = "EasyTier-Rust-v$TestVersion-windows-x64"
$packageRoot = Join-Path $projectRoot "dist\$packageName"
$zipPath = Join-Path $projectRoot "dist\$packageName.zip"

if ($TestVersion -notmatch '^[0-9A-Za-z.-]+$') {
    throw 'TestVersion may only contain letters, numbers, dots and hyphens.'
}

Push-Location $projectRoot
try {
    if (-not $SkipBuild) {
        cargo build --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed: $LASTEXITCODE" }
    }

    $executable = Join-Path $projectRoot 'target\debug\easytier-gui-native.exe'
    $imageBytes = [System.IO.File]::ReadAllBytes($executable)
    $peOffset = [BitConverter]::ToInt32($imageBytes, 0x3c)
    $machine = [BitConverter]::ToUInt16($imageBytes, $peOffset + 4)
    $subsystem = [BitConverter]::ToUInt16($imageBytes, $peOffset + 24 + 68)
    if ($machine -ne 0x8664) { throw 'Expected an x64 executable.' }
    if ($subsystem -ne 2) { throw 'Expected Windows GUI subsystem; this build would open a console.' }

    New-Item -ItemType Directory -Path $packageRoot -Force | Out-Null
    foreach ($name in @('easytier-gui-native.exe', 'Packet.dll', 'wintun.dll', 'WinDivert64.sys')) {
        $source = Join-Path $projectRoot "target\debug\$name"
        if (-not (Test-Path -LiteralPath $source)) { throw "Missing runtime file: $name" }
        Copy-Item -LiteralPath $source -Destination (Join-Path $packageRoot $name) -Force
    }
    Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE') -Destination (Join-Path $packageRoot 'LICENSE') -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'assets\PRIMEICONS-LICENSE') -Destination (Join-Path $packageRoot 'PRIMEICONS-LICENSE') -Force
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'test-release-notes.md') -Destination (Join-Path $packageRoot '测试说明.md') -Force
    $revision = (git -C (Join-Path $projectRoot 'upstream') rev-parse HEAD).Trim()
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read upstream revision.' }

    @"
EasyTier Native Rust GUI
Test version: $TestVersion
Platform: Windows x64
Build profile: debug (Windows GUI subsystem, no automatic console)
Built at: $([DateTimeOffset]::Now.ToString('o'))
Upstream: https://github.com/EasyTier/EasyTier
Upstream revision: $revision
Local application source: $projectRoot
License: LGPL-3.0-or-later; see LICENSE.
PrimeIcons: MIT; see PRIMEICONS-LICENSE.
Packet.dll, wintun.dll and WinDivert64.sys are copied unchanged from the pinned EasyTier source.
The Windows system Chinese font is loaded at runtime and is not redistributed.
"@ | Set-Content -LiteralPath (Join-Path $packageRoot 'BUILD-INFO.txt') -Encoding utf8

    $hashes = Get-ChildItem -LiteralPath $packageRoot -File |
        Where-Object { $_.Name -ne 'SHA256SUMS.txt' } |
        Sort-Object Name |
        ForEach-Object {
            $fileHash = Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256
            "$($fileHash.Hash.ToLowerInvariant())  $($_.Name)"
        }
    $hashes | Set-Content -LiteralPath (Join-Path $packageRoot 'SHA256SUMS.txt') -Encoding utf8

    Compress-Archive -LiteralPath $packageRoot -DestinationPath $zipPath -CompressionLevel Optimal -Force
    Get-Item -LiteralPath $zipPath | Format-List FullName,Length
    Get-FileHash -LiteralPath $zipPath -Algorithm SHA256 | Format-List Hash
} finally {
    Pop-Location
}
