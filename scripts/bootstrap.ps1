param(
    [string]$Proxy = ''
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (-not [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::Windows)) {
    throw 'This dependency bootstrap script currently supports Windows x64 only.'
}
if ([System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture.ToString() -ne 'X64') {
    throw 'Run this script from a Windows x64 PowerShell process.'
}
foreach ($command in @('git.exe', 'curl.exe', 'cargo.exe')) {
    if (-not (Get-Command $command -ErrorAction SilentlyContinue)) {
        throw "Required tool not found: $command"
    }
}

function Get-VerifiedArchive {
    param([string]$Uri, [string]$Destination, [string]$ExpectedSha256)
    if (Test-Path -LiteralPath $Destination) {
        $existingHash = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash
        if ($existingHash -eq $ExpectedSha256) {
            return
        }
    }
    $curlArguments = @('--fail', '--location', '--silent', '--show-error', '--retry', '2', '--connect-timeout', '20')
    if ($Proxy) {
        $curlArguments += @('--proxy', $Proxy)
    }
    $curlArguments += @($Uri, '--output', $Destination)
    & curl.exe @curlArguments
    if ($LASTEXITCODE -ne 0) {
        throw "Download failed: $Uri"
    }
    $actualHash = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash
    if ($actualHash -ne $ExpectedSha256) {
        throw "SHA-256 mismatch: $Destination"
    }
}

Push-Location $projectRoot
try {
    $gitArguments = @()
    if ($Proxy) {
        $gitArguments += @('-c', "http.proxy=$Proxy")
    }
    $gitArguments += @('submodule', 'update', '--init', '--recursive')
    & git @gitArguments
    if ($LASTEXITCODE -ne 0) {
        throw 'Cannot initialize the pinned EasyTier submodule.'
    }

    $toolsRoot = Join-Path $projectRoot 'tools'
    New-Item -ItemType Directory -Path $toolsRoot -Force | Out-Null
    $protocArchive = Join-Path $toolsRoot 'protoc.zip'
    $protocRoot = Join-Path $toolsRoot 'protoc'
    if (-not (Test-Path -LiteralPath (Join-Path $protocRoot 'bin\protoc.exe'))) {
        Get-VerifiedArchive `
            -Uri 'https://github.com/protocolbuffers/protobuf/releases/download/v26.0-rc1/protoc-26.0-rc-1-win64.zip' `
            -Destination $protocArchive `
            -ExpectedSha256 '61d80fdd57b9ea1072625085cbad085dd00310652ea494b8e38c6b76c9ee0516'
        Expand-Archive -LiteralPath $protocArchive -DestinationPath $protocRoot -Force
    }

    $clangArchive = Join-Path $toolsRoot 'libclang.zip'
    $clangRoot = Join-Path $toolsRoot 'libclang'
    $clangLibrary = Join-Path $clangRoot 'libclang-18.1.1.data\platlib\clang\native\libclang.dll'
    if (-not (Test-Path -LiteralPath $clangLibrary)) {
        Get-VerifiedArchive `
            -Uri 'https://files.pythonhosted.org/packages/0b/2d/3f480b1e1d31eb3d6de5e3ef641954e5c67430d5ac93b7fa7e07589576c7/libclang-18.1.1-py2.py3-none-win_amd64.whl' `
            -Destination $clangArchive `
            -ExpectedSha256 '4dd2d3b82fab35e2bf9ca717d7b63ac990a3519c7e312f19fa8e86dcc712f7fb'
        Expand-Archive -LiteralPath $clangArchive -DestinationPath $clangRoot -Force
    }

    . (Join-Path $PSScriptRoot 'env.ps1')
    & $env:PROTOC --version
    if ($LASTEXITCODE -ne 0) {
        throw 'The Protobuf compiler did not start successfully.'
    }
    if (-not (Test-Path -LiteralPath $clangLibrary)) {
        throw 'libclang.dll is missing after dependency preparation.'
    }
    Write-Output 'Dependencies are ready. Run: . .\scripts\env.ps1'
    Write-Output 'Then run: cargo build --locked'
} finally {
    Pop-Location
}
