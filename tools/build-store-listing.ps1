# Validates DisplayRig PDP XML files and screenshots, then builds a StoreBroker submission package under target/store.
param(
    [string]$OutPath = 'target/store',
    [string]$OutName = 'DisplayRig',
    [string]$AppxPath = '',
    [switch]$SkipStoreBroker
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$storeDir = Join-Path $repoRoot 'store'
$pdpsRoot = Join-Path $storeDir 'pdps'
$mediaDir = Join-Path $storeDir 'media'
$configPath = Join-Path $storeDir 'sbconfig.json'

if (-not (Test-Path -LiteralPath $configPath)) { throw "Missing $configPath" }
if (-not (Test-Path -LiteralPath $pdpsRoot)) { throw "Missing $pdpsRoot" }
if (-not (Test-Path -LiteralPath $mediaDir)) { throw "Missing $mediaDir" }

$pdpFiles = @(Get-ChildItem -Path $pdpsRoot -Filter 'pdp.xml' -Recurse | Sort-Object FullName)
if ($pdpFiles.Count -eq 0) { throw "No pdp.xml files found under $pdpsRoot" }

$errors = [System.Collections.Generic.List[string]]::new()
$checkedImages = @{}

function Check-Image([string]$Locale, [string]$ImageName) {
    $localePath = Join-Path (Join-Path $storeDir $Locale) $ImageName
    $sharedPath = Join-Path $mediaDir $ImageName
    $resolved = if (Test-Path -LiteralPath $localePath) { $localePath } elseif (Test-Path -LiteralPath $sharedPath) { $sharedPath } else { $null }
    if (-not $resolved) {
        $errors.Add("${Locale}: missing screenshot '$ImageName' in store/$Locale or store/media")
        return
    }
    if (-not $checkedImages.ContainsKey($resolved)) {
        $img = [System.Drawing.Image]::FromFile($resolved)
        try {
            if ($img.Width -lt 1366 -or $img.Height -lt 768) {
                $errors.Add("${resolved}: below minimum Store resolution 1366x768 ($($img.Width)x$($img.Height))")
            }
            $ratio = [math]::Abs(($img.Width / $img.Height) - (16.0 / 9.0))
            if ($ratio -gt 0.02) {
                $errors.Add("${resolved}: expected 16:9 aspect ratio ($($img.Width)x$($img.Height))")
            }
        } finally {
            $img.Dispose()
        }
        $checkedImages[$resolved] = $true
    }
}

foreach ($file in $pdpFiles) {
    $locale = $file.Directory.Name
    [xml]$doc = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8
    $ns = New-Object System.Xml.XmlNamespaceManager($doc.NameTable)
    $ns.AddNamespace('p', 'http://schemas.microsoft.com/appx/2012/ProductDescription')

    $desc = ($doc.SelectSingleNode('/p:ProductDescription/p:Description', $ns).InnerText).Trim()
    $shortDesc = ($doc.SelectSingleNode('/p:ProductDescription/p:ShortDescription', $ns).InnerText).Trim()
    $releaseNotes = ($doc.SelectSingleNode('/p:ProductDescription/p:ReleaseNotes', $ns).InnerText).Trim()

    if (-not $desc) { $errors.Add("${locale}: Description is empty") }
    elseif ($desc.Length -gt 10000) { $errors.Add("${locale}: Description exceeds 10000 chars ($($desc.Length))") }

    if ($shortDesc.Length -gt 500) { $errors.Add("${locale}: ShortDescription exceeds 500 chars ($($shortDesc.Length))") }
    if ($releaseNotes.Length -gt 1500) { $errors.Add("${locale}: ReleaseNotes exceeds 1500 chars ($($releaseNotes.Length))") }

    $keywords = @($doc.SelectNodes('/p:ProductDescription/p:Keywords/p:Keyword', $ns) | ForEach-Object { $_.InnerText.Trim() } | Where-Object { $_ })
    if ($keywords.Count -gt 7) { $errors.Add("${locale}: Keywords exceed Store limit of 7 ($($keywords.Count))") }
    $totalWords = 0
    foreach ($kw in $keywords) {
        if ($kw.Length -gt 40) { $errors.Add("${locale}: Keyword '$kw' exceeds 40 chars ($($kw.Length))") }
        $totalWords += ($kw -split '\s+').Count
    }
    if ($totalWords -gt 21) { $errors.Add("${locale}: Total keyword words ($totalWords) exceed Store limit of 21") }

    $features = @($doc.SelectNodes('/p:ProductDescription/p:AppFeatures/p:AppFeature', $ns) | ForEach-Object { $_.InnerText.Trim() } | Where-Object { $_ })
    if ($features.Count -gt 20) { $errors.Add("${locale}: AppFeatures exceed Store limit of 20 ($($features.Count))") }
    foreach ($feat in $features) {
        if ($feat.Length -gt 200) { $errors.Add("${locale}: AppFeature exceeds 200 chars ($($feat.Length))") }
    }

    $captions = @($doc.SelectNodes('/p:ProductDescription/p:ScreenshotCaptions/p:Caption', $ns))
    if ($captions.Count -eq 0) { $errors.Add("${locale}: no DesktopImage screenshots defined") }
    elseif ($captions.Count -gt 30) { $errors.Add("${locale}: screenshots exceed Store limit of 30 ($($captions.Count))") }
    foreach ($cap in $captions) {
        $imgName = $cap.GetAttribute('DesktopImage')
        $capText = $cap.InnerText.Trim()
        if (-not $imgName) { $errors.Add("${locale}: Caption missing DesktopImage attribute") }
        else { Check-Image $locale $imgName }
        if ($capText.Length -gt 200) { $errors.Add("${locale}: Caption for '$imgName' exceeds 200 chars ($($capText.Length))") }
    }

    Write-Host "Validated ${locale}: $($captions.Count) screenshots, $($features.Count) features, $($keywords.Count) keywords ($totalWords words)"
}

if ($errors.Count -gt 0) {
    $errors | ForEach-Object { Write-Error $_ }
    throw "Store listing validation failed with $($errors.Count) error(s)."
}

if ($SkipStoreBroker) {
    Write-Host 'Validation passed (StoreBroker packaging skipped).'
    return
}

if (-not (Get-Module -ListAvailable -Name StoreBroker)) {
    throw "PowerShell module 'StoreBroker' is not installed. Install it with: Install-Module -Name StoreBroker -Scope CurrentUser"
}

$global:SBDisableTelemetry = $true
Import-Module StoreBroker -ErrorAction Stop

$fullOutPath = Join-Path $repoRoot $OutPath
New-Item -ItemType Directory -Force -Path $fullOutPath | Out-Null

$sbParams = @{
    ConfigPath            = $configPath
    PDPRootPath           = $pdpsRoot
    ImagesRootPath        = $storeDir
    MediaFallbackLanguage = 'media'
    OutPath               = $fullOutPath
    OutName               = $OutName
}
if ($AppxPath) {
    $sbParams['AppxPath'] = (Resolve-Path -LiteralPath $AppxPath).Path
}

New-SubmissionPackage @sbParams
Write-Host "StoreBroker package ready: $(Join-Path $fullOutPath "$OutName.json") and $(Join-Path $fullOutPath "$OutName.zip")"
