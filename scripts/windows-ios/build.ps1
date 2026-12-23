# Run from a Windows x64 development environment with Rust, CMake, Node and Python 3.12.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Python,
    [string]$Destination = (Join-Path $PSScriptRoot '..\..\target\windows-ios')
)
$ErrorActionPreference = 'Stop'
$Python = (Get-Item -LiteralPath $Python).FullName
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$dest = (New-Item -ItemType Directory -Path $Destination -Force).FullName
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
$env:LC_ALL = 'en_US.UTF-8'
function Invoke-SkyphoneBuildStep {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program returned exit code $LASTEXITCODE" }
}
Push-Location -LiteralPath $repo
try {
    Invoke-SkyphoneBuildStep $Python @('-c', 'import sys; assert sys.version_info[:2] == (3,12) and sys.maxsize > 2**32')
    if (Test-Path -LiteralPath "$dest\runtime\python.exe") {
        throw 'Choose a fresh destination instead of modifying a portable runtime.'
    }
    Invoke-SkyphoneBuildStep $Python @('-m','venv',"$dest\runtime")
    Invoke-SkyphoneBuildStep "$dest\runtime\Scripts\python.exe" @('-m','pip','install','-r',"$PSScriptRoot\requirements.txt")
    Push-Location -LiteralPath app
    try {
        if (-not (Test-Path -LiteralPath 'node_modules')) { Invoke-SkyphoneBuildStep 'npm.cmd' @('ci') }
        Invoke-SkyphoneBuildStep 'npm.cmd' @('run','build')
    } finally { Pop-Location }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
    $flags = @('build','--locked','--release','--target-dir',$target)
    Invoke-SkyphoneBuildStep 'cargo' ($flags + @('--features','ios','--bin','skyphone'))
    Invoke-SkyphoneBuildStep 'cargo' ($flags + @('--manifest-path','app/src-tauri/Cargo.toml','--bin','skyphone-app','--features','tauri/custom-protocol,windows-iphone-usb'))
    foreach ($item in 'skyphone.exe','skyphone-app.exe','WebView2Loader.dll') {
        if (Test-Path -LiteralPath "$target\release\$item") {
            Copy-Item -LiteralPath "$target\release\$item" -Destination $dest -Force
        }
    }
    if ((rustc -vV | Select-String 'host: .*windows-gnu')) {
        foreach ($dll in 'libgcc_s_seh-1.dll','libstdc++-6.dll','libwinpthread-1.dll') {
            $bin = Split-Path -Parent (Get-Command 'g++.exe' -CommandType Application).Source
            Copy-Item -LiteralPath (Join-Path $bin $dll) -Destination $dest
        }
    }
    Copy-Item -LiteralPath 'LICENSE','LICENSES' -Destination $dest -Recurse -Force
    Write-Output "Desktop client built in $dest"
} finally { Pop-Location }
