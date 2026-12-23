param([Parameter(Mandatory)][string]$Tag)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
$package = $metadata.packages | Where-Object name -eq 'displayrig'
$version = $package.version
if ($Tag -cne "v$version") {
    throw "Tag '$Tag' must match the Cargo version 'v$version'."
}

cargo build --release --locked --target x86_64-pc-windows-msvc

if ($version -match '^\d+\.\d+\.\d+$') {
    $msix = Join-Path 'target/msix' $Tag
    & "$PSScriptRoot/pack-msix.ps1" -RequireTelemetry -OutputDirectory $msix
    & "$PSScriptRoot/test-store-msix.ps1" -Tag $Tag -Directory $msix
}

New-Item -ItemType Directory -Path target/velopack-input -Force | Out-Null
Copy-Item target/x86_64-pc-windows-msvc/release/displayrig.exe target/velopack-input/
# The package ID keeps the install directory separate from saved profiles.
dnx "vpk@$env:VELOPACK_VERSION" --yes -- pack -u DisplayRig.App -v $version -p target/velopack-input `
    -e displayrig.exe -r win-x64 --packTitle DisplayRig --packAuthors ($package.authors -join ',') `
    --icon assets/displayrig.ico --noPortable

$manifest = Join-Path $env:VPK_OUTPUT_DIR 'assets.win.json'
$assets = Get-Content -Raw $manifest | ConvertFrom-Json -NoEnumerate
$installer = $assets | Where-Object Type -eq 'Installer'
$name = "DisplayRig-$version-windows-x64-Setup.exe"
Rename-Item -LiteralPath (Join-Path $env:VPK_OUTPUT_DIR $installer.RelativeFileName) -NewName $name
$installer.RelativeFileName = $name
ConvertTo-Json -InputObject $assets -Compress | Set-Content -LiteralPath $manifest
