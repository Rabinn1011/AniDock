# Builds a release of the app into dist\ (8.5):
#   dist\<Name>-Setup-<version>.exe        the installer (the dock and settings exes packed inside)
#   dist\<Name>-<version>-portable.zip     the same two exes + LICENSE + README, to unzip and run
#
# Usage (from anywhere):  powershell -ExecutionPolicy Bypass -File tools\package.ps1
#
# Order matters: the installer packs the release exes in while it's compiled (setup\build.rs
# reads them from the folder in ANIDOCK_PAYLOAD), so they're built first.

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

# Names and version from the source of truth (src\brand.rs, Cargo.toml).
$brand = Get-Content src\brand.rs -Raw
$name = [regex]::Match($brand, 'pub const NAME: &str = "([^"]+)"').Groups[1].Value
$exe = [regex]::Match($brand, 'pub const EXE: &str = "([^"]+)"').Groups[1].Value
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
if (-not $name -or -not $exe -or -not $version) { throw "couldn't read the name / version" }

# A running exe can't be overwritten by the build.
$release = Join-Path $root 'target\release'
$running = Get-Process $exe, "$exe-settings" -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($release, [StringComparison]::OrdinalIgnoreCase) }
if ($running) {
    throw "$name is running from target\release: exit it first (right-click menu > Exit), its exe can't be replaced while it runs."
}

function Invoke-Cargo([string[]]$CargoArgs) {
    # cargo writes its progress to stderr; don't let PowerShell treat that as a failure.
    $ErrorActionPreference = 'Continue'
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo $($CargoArgs -join ' ') failed" }
}

Write-Host "Building $name $version (dock + settings)..."
Invoke-Cargo @('build', '--release')

Write-Host "Building the installer..."
$env:ANIDOCK_PAYLOAD = $release
try { Invoke-Cargo @('build', '--release', '-p', "$exe-setup") }
finally { Remove-Item Env:ANIDOCK_PAYLOAD -ErrorAction SilentlyContinue }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$setup = Join-Path $dist "$name-Setup-$version.exe"
Copy-Item (Join-Path $release "$exe-setup.exe") $setup -Force

$stage = Join-Path $dist 'portable'
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory $stage | Out-Null
Copy-Item (Join-Path $release "$exe.exe"), (Join-Path $release "$exe-settings.exe"), LICENSE, README.md $stage
$zip = Join-Path $dist "$name-$version-portable.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Remove-Item -Recurse -Force $stage

Write-Host "Done:"
Get-ChildItem $dist -File | ForEach-Object { "  {0}  ({1:N2} MB)" -f $_.Name, ($_.Length / 1MB) }
