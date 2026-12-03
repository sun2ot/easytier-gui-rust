$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (Test-Path -LiteralPath $vswhere) {
    $vsInstall = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($vsInstall) {
        $vsDev = Join-Path $vsInstall 'Common7\Tools\VsDevCmd.bat'
        $vsEnvironment = & $env:ComSpec /d /s /c "`"$vsDev`" -no_logo -arch=x64 >nul && set"
        foreach ($entry in $vsEnvironment) {
            if ($entry -match '^([^=]+)=(.*)$') {
                [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process')
            }
        }
    }
}
$protoc = Join-Path $projectRoot 'tools\protoc\bin\protoc.exe'
if (Test-Path -LiteralPath $protoc) {
    $env:PROTOC = $protoc
    $env:PROTOC_INCLUDE = Join-Path $projectRoot 'tools\protoc\include'
    $env:Path = "$(Split-Path -Parent $protoc);$env:Path"
}
$libclang = Join-Path $projectRoot 'tools\libclang\libclang-18.1.1.data\platlib\clang\native'
if (Test-Path -LiteralPath (Join-Path $libclang 'libclang.dll')) {
    $env:LIBCLANG_PATH = $libclang
}
