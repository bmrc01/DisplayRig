[CmdletBinding()]
param([string]$TargetDir, [string]$GallerySourceDir)

$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'test-winui-xaml.ps1')
& (Join-Path $PSScriptRoot 'test-winui-locales.ps1')
& (Join-Path $PSScriptRoot 'export-winui-navigation.ps1') -Check
& (Join-Path $PSScriptRoot 'import-winui-pane-tests.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-button.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-checkbox.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-radio-button.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-animated-tracks.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-controls.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-progress.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-title-bar.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-gallery.ps1') -Check
if ($GallerySourceDir) {
    & (Join-Path $PSScriptRoot 'export-winui-home.ps1') -SourceDir $GallerySourceDir -Check
}
& (Join-Path $PSScriptRoot 'export-winui-materials.ps1') -Check
& (Join-Path $PSScriptRoot 'export-winui-scrollbar.ps1') -Check
& (Join-Path $PSScriptRoot 'export-toolkit-settings.ps1') -Check
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $argsForCargo = @('test', '--locked', '--lib', '--example', 'gallery', '--features', 'visual-fixture')
    if ($TargetDir) { $argsForCargo += @('--target-dir', $TargetDir) }
    & cargo @argsForCargo
    if ($LASTEXITCODE -ne 0) { throw "Cargo parity tests failed ($LASTEXITCODE)." }
} finally {
    Pop-Location
}
