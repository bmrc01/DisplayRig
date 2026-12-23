[CmdletBinding()]
param(
    [string]$Executable = "$PSScriptRoot\..\target\x86_64-pc-windows-msvc\release\displayrig.exe",
    [string]$OutputDirectory = "$PSScriptRoot\..\target\msix",
    [string]$ExpectedSha256 = '',
    [string]$ExpectedTelemetryHost = 'https://us.i.posthog.com',
    [switch]$RequireTelemetry
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$exe = Get-Item -LiteralPath $Executable
$version = $exe.VersionInfo.ProductVersion
if ($exe.Name -ne 'displayrig.exe' -or $version -notmatch '^\d+\.\d+\.\d+$') {
    throw 'Pass a DisplayRig release executable with a stable three-part version.'
}
$cargoVersion = (Select-String -LiteralPath (Join-Path $repo 'Cargo.toml') -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
if ($cargoVersion -and $version -ne $cargoVersion) {
    throw "Executable version '$version' does not match Cargo.toml version '$cargoVersion'."
}
$sha256 = (Get-FileHash -LiteralPath $exe.FullName -Algorithm SHA256).Hash
if ($ExpectedSha256 -and ($sha256 -ine $ExpectedSha256.Trim())) {
    throw "Executable SHA256 '$sha256' does not match expected '$ExpectedSha256'."
}
$bytes = [System.IO.File]::ReadAllBytes($exe.FullName)
$ascii = [System.Text.Encoding]::ASCII.GetString($bytes)
$expectedToken = if ($env:POSTHOG_PROJECT_TOKEN) { $env:POSTHOG_PROJECT_TOKEN.Trim() } else { '' }
$hasToken = if ($expectedToken) {
    $ascii.Contains($expectedToken)
} else {
    $ascii -match 'phc_[A-Za-z0-9_-]{10,}'
}
$hasHost = if ($ExpectedTelemetryHost) { $ascii.Contains($ExpectedTelemetryHost.Trim()) } else { $true }
Write-Host "Packaging DisplayRig $version (SHA256=$sha256, TelemetryToken=$hasToken, TelemetryHost=$hasHost)"
if ($RequireTelemetry -and (-not $hasToken -or -not $hasHost)) {
    throw 'Release executable failed telemetry provenance verification (expected configured PostHog project token and ingestion host).'
}

$sdkBins = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$makeAppx = Get-ChildItem -LiteralPath $sdkBins -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName 'x64\makeappx.exe' } |
    Where-Object { Test-Path -LiteralPath $_ } |
    Select-Object -First 1
if (!$makeAppx) { throw 'MakeAppx.exe (x64) was not found. Install the Windows SDK.' }

$output = New-Item -ItemType Directory -Path $OutputDirectory -Force
$package = Join-Path $output.FullName "DisplayRig-$version-x64.msix"
$stage = Join-Path $output.FullName ('payload-' + [guid]::NewGuid().ToString('N'))
$assets = New-Item -ItemType Directory -Path (Join-Path $stage 'Assets') -Force

[xml]$manifest = Get-Content -LiteralPath (Join-Path $repo 'packaging\msix\AppxManifest.xml') -Raw
$manifest.Package.Identity.SetAttribute('Version', "$version.0")
$manifest.Save((Join-Path $stage 'AppxManifest.xml'))
Copy-Item -LiteralPath $exe.FullName -Destination $stage

Add-Type -AssemblyName System.Drawing
$source = [System.Drawing.Image]::FromFile((Join-Path $repo 'assets\displayrig.png'))
try {
    foreach ($logo in @(
        @{ Size = 50; File = 'StoreLogo.png' },
        @{ Size = 44; File = 'Square44x44Logo.png' },
        @{ Size = 150; File = 'Square150x150Logo.png' }
    )) {
        $size = [int]$logo.Size
        $bitmap = [System.Drawing.Bitmap]::new($size, $size)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        try {
            $graphics.Clear([System.Drawing.Color]::Transparent)
            $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $graphics.DrawImage($source, 0, 0, $size, $size)
            $bitmap.Save((Join-Path $assets.FullName $logo.File), [System.Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $graphics.Dispose()
            $bitmap.Dispose()
        }
    }
} finally {
    $source.Dispose()
}

# Microsoft signs the Store submission. Sign a separate copy for local sideloading.
& $makeAppx pack /d $stage /p $package /o
if ($LASTEXITCODE -ne 0) { throw "MakeAppx failed (exit $LASTEXITCODE)." }
Get-Item -LiteralPath $package
