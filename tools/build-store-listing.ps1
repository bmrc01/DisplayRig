# Validates DisplayRig PDP XML files and screenshots, then builds a StoreBroker submission package under target/store.
param(
    [string]$OutPath = 'target/store',
    [string]$OutName = 'DisplayRig',
    [string]$AppxPath = '',
    [string]$ExpectedVersion = '',
    [switch]$SkipStoreBroker
)

$ErrorActionPreference = 'Stop'
$VerbosePreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Drawing

$storeBrokerVersion = '1.21.2'
$requiredLocales = @('en-US', 'pt-BR')
$maxScreenshotBytes = 50MB

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$storeDir = Join-Path $repoRoot 'store'
$pdpsRoot = Join-Path $storeDir 'pdps'
$mediaDir = Join-Path $storeDir 'media'
$configPath = Join-Path $storeDir 'sbconfig.json'
$manifestPath = Join-Path $repoRoot 'packaging\msix\AppxManifest.xml'

if (-not (Test-Path -LiteralPath $configPath)) { throw "Missing $configPath" }
if (-not (Test-Path -LiteralPath $pdpsRoot)) { throw "Missing $pdpsRoot" }
if (-not (Test-Path -LiteralPath $mediaDir)) { throw "Missing $mediaDir" }
if (-not (Test-Path -LiteralPath $manifestPath)) { throw "Missing $manifestPath" }

[xml]$appxManifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8
$manifestNs = New-Object System.Xml.XmlNamespaceManager($appxManifest.NameTable)
$manifestNs.AddNamespace('m', 'http://schemas.microsoft.com/appx/manifest/foundation/windows10')
$manifestLocales = @{}
foreach ($res in $appxManifest.SelectNodes('/m:Package/m:Resources/m:Resource', $manifestNs)) {
    $lang = ($res.GetAttribute('Language')).Trim()
    if ($lang) { $manifestLocales[$lang.ToLowerInvariant()] = $lang }
}

if ($ExpectedVersion -and $ExpectedVersion -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+$') {
    throw "Invalid ExpectedVersion '$ExpectedVersion' (expected X.Y.Z)."
}

$pdpFiles = @(Get-ChildItem -Path $pdpsRoot -Filter 'pdp.xml' -Recurse | Sort-Object FullName)
if ($pdpFiles.Count -eq 0) { throw "No pdp.xml files found under $pdpsRoot" }

$errors = [System.Collections.Generic.List[string]]::new()
$checkedImages = @{}
$seenLocales = @{}

function Check-Image([string]$Locale, [string]$ImageName) {
    $localeDir = Join-Path $storeDir $Locale
    $localeMatches = if (Test-Path -LiteralPath $localeDir -PathType Container) {
        @(Get-ChildItem -Path $localeDir -Recurse -File -Filter $ImageName)
    } else { @() }
    $sharedMatches = @(Get-ChildItem -Path $mediaDir -Recurse -File -Filter $ImageName)

    if ($localeMatches.Count -gt 1) {
        $errors.Add("${Locale}: duplicate screenshot '$ImageName' found under store/$Locale")
        return
    }
    if ($localeMatches.Count -eq 0 -and $sharedMatches.Count -gt 1) {
        $errors.Add("${Locale}: duplicate screenshot '$ImageName' found under store/media")
        return
    }

    $resolvedFile = if ($localeMatches.Count -eq 1) { $localeMatches[0] } elseif ($sharedMatches.Count -eq 1) { $sharedMatches[0] } else { $null }
    if (-not $resolvedFile) {
        $errors.Add("${Locale}: missing screenshot '$ImageName' in store/$Locale or store/media")
        return
    }

    $resolved = $resolvedFile.FullName
    if (-not $checkedImages.ContainsKey($resolved)) {
        if ($resolvedFile.Extension -ine '.png') {
            $errors.Add("${resolved}: desktop screenshots must be PNG")
        }
        if ($resolvedFile.Length -gt $maxScreenshotBytes) {
            $errors.Add("${resolved}: exceeds 50 MB Store limit ($($resolvedFile.Length) bytes)")
        }
        $img = [System.Drawing.Image]::FromFile($resolved)
        try {
            if ($img.RawFormat.Guid -ne [System.Drawing.Imaging.ImageFormat]::Png.Guid) {
                $errors.Add("${resolved}: image payload is not valid PNG")
            }
            if ($img.Width -lt 1366 -or $img.Height -lt 768) {
                $errors.Add("${resolved}: below minimum Store resolution 1366x768 ($($img.Width)x$($img.Height))")
            }
            if ($img.Width -gt 3840 -or $img.Height -gt 2160) {
                $errors.Add("${resolved}: exceeds maximum Store resolution 3840x2160 ($($img.Width)x$($img.Height))")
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
    $localeKey = $locale.ToLowerInvariant()
    if ($seenLocales.ContainsKey($localeKey)) {
        $errors.Add("Duplicate locale PDP found for '$locale' and '$($seenLocales[$localeKey])'")
        continue
    }
    $seenLocales[$localeKey] = $locale

    [xml]$doc = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8
    $ns = New-Object System.Xml.XmlNamespaceManager($doc.NameTable)
    $ns.AddNamespace('p', 'http://schemas.microsoft.com/appx/2012/ProductDescription')

    $appStoreName = ($doc.SelectSingleNode('/p:ProductDescription/p:AppStoreName', $ns).InnerText).Trim()
    $desc = ($doc.SelectSingleNode('/p:ProductDescription/p:Description', $ns).InnerText).Trim()
    $shortDesc = ($doc.SelectSingleNode('/p:ProductDescription/p:ShortDescription', $ns).InnerText).Trim()
    $releaseNotes = ($doc.SelectSingleNode('/p:ProductDescription/p:ReleaseNotes', $ns).InnerText).Trim()

    if ($manifestLocales.ContainsKey($localeKey) -and $appStoreName) {
        $errors.Add("${locale}: AppStoreName must be empty because AppxManifest.xml declares DisplayName for ${locale}")
    } elseif (-not $manifestLocales.ContainsKey($localeKey) -and -not $appStoreName) {
        $errors.Add("${locale}: AppStoreName must be set because AppxManifest.xml does not localize this language")
    }

    if (-not $desc) { $errors.Add("${locale}: Description is empty") }
    elseif ($desc.Length -gt 10000) { $errors.Add("${locale}: Description exceeds 10000 chars ($($desc.Length))") }

    if ($shortDesc.Length -gt 1000) { $errors.Add("${locale}: ShortDescription exceeds 1000 chars ($($shortDesc.Length))") }
    if ($releaseNotes.Length -gt 1500) { $errors.Add("${locale}: ReleaseNotes exceeds 1500 chars ($($releaseNotes.Length))") }
    if ($ExpectedVersion) {
        $firstLine = ($releaseNotes -split "\r?\n")[0].Trim()
        if ($firstLine -cne "DisplayRig $ExpectedVersion") {
            $errors.Add("${locale}: ReleaseNotes first line must be 'DisplayRig $ExpectedVersion' (got '$firstLine')")
        }
    }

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
    elseif ($captions.Count -gt 10) { $errors.Add("${locale}: desktop screenshots exceed Store limit of 10 ($($captions.Count))") }
    foreach ($cap in $captions) {
        $imgName = $cap.GetAttribute('DesktopImage')
        $capText = $cap.InnerText.Trim()
        if (-not $imgName) { $errors.Add("${locale}: Caption missing DesktopImage attribute") }
        else { Check-Image $locale $imgName }
        if ($capText.Length -gt 200) { $errors.Add("${locale}: Caption for '$imgName' exceeds 200 chars ($($capText.Length))") }
    }

    Write-Host "Validated ${locale}: $($captions.Count) screenshots, $($features.Count) features, $($keywords.Count) keywords ($totalWords words)"
}

foreach ($reqLocale in $requiredLocales) {
    if (-not $seenLocales.ContainsKey($reqLocale.ToLowerInvariant())) {
        $errors.Add("Missing required locale PDP: store/pdps/$reqLocale/pdp.xml")
    }
}

if ($errors.Count -gt 0) {
    foreach ($err in $errors) {
        Write-Error $err -ErrorAction Continue
    }
    throw "Store listing validation failed with $($errors.Count) error(s)."
}

if ($SkipStoreBroker) {
    Write-Host 'Validation passed (StoreBroker packaging skipped).'
    return
}

if (-not (Get-Module -ListAvailable -Name StoreBroker | Where-Object { $_.Version -eq [version]$storeBrokerVersion })) {
    throw "PowerShell module 'StoreBroker' $storeBrokerVersion is not installed. Install it with: Install-Module -Name StoreBroker -RequiredVersion $storeBrokerVersion -Scope CurrentUser"
}

Import-Module StoreBroker -RequiredVersion $storeBrokerVersion -ErrorAction Stop
$global:SBDisableTelemetry = $true
$global:SBLoggingEnabled = $false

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
    $sbParams['AppxPath'] = @((Resolve-Path -LiteralPath $AppxPath).Path)
}

New-SubmissionPackage @sbParams
Write-Host "StoreBroker package ready: $(Join-Path $fullOutPath "$OutName.json") and $(Join-Path $fullOutPath "$OutName.zip")"
