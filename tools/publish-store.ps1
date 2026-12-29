# Publishes DisplayRig to Microsoft Store via StoreBroker.
# With -ReleaseTag (or -AppxPath), submits both the MSIX package (-ReplacePackages) and localized listings (-UpdateListings) atomically.
# Without a package, updates listings only (-UpdateListings), preserving existing packages, pricing, markets, visibility, and trailers.
param(
    [string]$ProductId = $(if ($env:PRODUCT_ID) { $env:PRODUCT_ID } elseif ($env:MSSTORE_PRODUCT_ID) { $env:MSSTORE_PRODUCT_ID } else { '9P0VGMPCNXVK' }),
    [string]$TenantId = $(if ($env:TENANT_ID) { $env:TENANT_ID } else { $env:MSSTORE_TENANT_ID }),
    [string]$ClientId = $(if ($env:CLIENT_ID) { $env:CLIENT_ID } elseif ($env:MSSTORE_CLIENT_ID) { $env:MSSTORE_CLIENT_ID } else { $env:MSSTORE_RELEASE_CLIENT_ID }),
    [string]$ClientSecret = $(if ($env:CLIENT_SECRET) { $env:CLIENT_SECRET } elseif ($env:MSSTORE_CLIENT_SECRET) { $env:MSSTORE_CLIENT_SECRET } else { $env:MSSTORE_RELEASE_CLIENT_SECRET }),
    [string]$ReleaseTag = $env:RELEASE_TAG,
    [string]$AppxPath = '',
    [string]$OutPath = 'target/store',
    [string]$OutName = 'DisplayRig',
    [ValidateSet('Manual', 'Immediate')]
    [string]$PublishMode = 'Manual',
    [ValidateRange(1, 3600)]
    [int]$CommitPollTimeoutSeconds = 600,
    [ValidateRange(5, 300)]
    [int]$CommitPollIntervalSeconds = 20,
    [switch]$AllowDropListings,
    [switch]$AllowDropPromotionalImages,
    [switch]$Commit
)

$ErrorActionPreference = 'Stop'
$VerbosePreference = 'SilentlyContinue'
$storeBrokerVersion = '1.21.2'

function Redact-Secrets([string]$Text) {
    if (-not $Text) { return '' }
    $sanitized = [regex]::Replace($Text, 'https://[^\s"''<>]*blob\.core\.windows\.net[^\s"''<>]*', '<redacted-blob-url>')
    $sanitized = [regex]::Replace($sanitized, '([?&](?:sig|se|sp|sv|sr)=)[^&\s"''<>]+', '$1<redacted>')
    return $sanitized
}

if ($ProductId -cne '9P0VGMPCNXVK' -or -not $TenantId -or -not $ClientId -or -not $ClientSecret -or
    $TenantId -notmatch '^[a-zA-Z0-9.-]+$') {
    throw 'Invalid or missing StoreBroker credentials/configuration.'
}

$expectedVersion = ''
if ($ReleaseTag) {
    if ($ReleaseTag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
        throw "Invalid ReleaseTag '$ReleaseTag' (expected vX.Y.Z)."
    }
    $expectedVersion = $ReleaseTag.Substring(1)
    if (-not $AppxPath) {
        $AppxPath = "submission/DisplayRig-$expectedVersion-x64.msix"
    }
}

$buildArgs = @{
    OutPath = $OutPath
    OutName = $OutName
}
if ($AppxPath) {
    $msix = Get-Item -LiteralPath $AppxPath
    $buildArgs['AppxPath'] = $msix.FullName
}
if ($expectedVersion) {
    $buildArgs['ExpectedVersion'] = $expectedVersion
}

& (Join-Path $PSScriptRoot 'build-store-listing.ps1') @buildArgs

Import-Module StoreBroker -RequiredVersion $storeBrokerVersion -ErrorAction Stop
# Disable StoreBroker telemetry and file logging after import so SAS URLs are never persisted to disk.
$global:SBDisableTelemetry = $true
$global:SBLoggingEnabled = $false

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$fullOutPath = Join-Path $repoRoot $OutPath
$jsonPath = Join-Path $fullOutPath "$OutName.json"
$zipPath = Join-Path $fullOutPath "$OutName.zip"
$localPayload = Get-Content -LiteralPath $jsonPath -Raw -Encoding UTF8 | ConvertFrom-Json
$localLocales = @($localPayload.listings.PSObject.Properties.Name | ForEach-Object { $_.ToLowerInvariant() })

try {
    $secureSecret = ConvertTo-SecureString $ClientSecret -AsPlainText -Force
    $credential = New-Object System.Management.Automation.PSCredential($ClientId, $secureSecret)
    Set-StoreBrokerAuthentication -TenantId $TenantId -Credential $credential

    $app = Get-Application -AppId $ProductId -NoStatus
    if ($app.id -ne $ProductId -or $app.packageIdentityName -cne 'bmrc.DisplayRig' -or
        -not $app.lastPublishedApplicationSubmission.id) {
        throw "Expected the published DisplayRig product (got $($app.id) / $($app.packageIdentityName))."
    }
    if ($null -ne $app.pendingApplicationSubmission) {
        throw "Pending submission ($($app.pendingApplicationSubmission.id)) already exists in Partner Center. Resolve it before retrying."
    }

    # Guard against accidentally deleting remote-only listings or promotional images managed in Partner Center.
    $published = Get-ApplicationSubmission -AppId $ProductId -SubmissionId $app.lastPublishedApplicationSubmission.id -NoStatus
    if ($published.listings) {
        $remoteLocales = @($published.listings.PSObject.Properties.Name | ForEach-Object { $_.ToLowerInvariant() })
        $droppedLocales = @($remoteLocales | Where-Object { $localLocales -notcontains $_ })
        if ($droppedLocales.Count -gt 0 -and -not $AllowDropListings) {
            throw "Refusing to drop published Store listing locale(s) not present in store/pdps: $($droppedLocales -join ', '). Add their PDPs or pass -AllowDropListings."
        }
        if (-not $AllowDropPromotionalImages) {
            foreach ($prop in $published.listings.PSObject.Properties) {
                $promoImages = @($prop.Value.baseListing.images | Where-Object { $_.imageType -and $_.imageType -ine 'Screenshot' })
                if ($promoImages.Count -gt 0) {
                    $types = ($promoImages | ForEach-Object { $_.imageType } | Select-Object -Unique) -join ', '
                    throw "Refusing to overwrite published listing '$($prop.Name)' containing promotional image(s) [$types] absent from PDPs. Add them to AdditionalAssets or pass -AllowDropPromotionalImages."
                }
            }
        }
    }

    $updateArgs = @{
        AppId                       = $ProductId
        SubmissionDataPath          = $jsonPath
        PackagePath                 = $zipPath
        UpdateListings              = $true
        UpdateNotesForCertification = $true
        TargetPublishMode           = $PublishMode
        NoStatus                    = $true
    }
    if ($AppxPath) {
        $updateArgs['ReplacePackages'] = $true
    }

    # The second return value is the signed Azure Blob upload URL; never log it.
    $submissionId, $null = Update-ApplicationSubmission @updateArgs
    Write-Host "Updated Store submission $submissionId (ReplacePackages=$([bool]$AppxPath), UpdateListings=True, PublishMode=$PublishMode)."

    if (-not $Commit) {
        Write-Host "Submission $submissionId left uncommitted. Complete it via Complete-ApplicationSubmission -AppId $ProductId -SubmissionId $submissionId (do not edit in Partner Center if completing via API)."
        return
    }

    Complete-ApplicationSubmission -AppId $ProductId -SubmissionId $submissionId -NoStatus

    $pendingCommitStatuses = @('PendingCommit', 'CommitStarted')
    $acceptedStatuses = @('PreProcessing', 'Certification', 'PendingPublication', 'Release', 'Publishing', 'Published')
    $portalUrl = "https://partner.microsoft.com/en-us/dashboard/products/$ProductId/submissions/$submissionId/"
    $deadline = (Get-Date).AddSeconds($CommitPollTimeoutSeconds)
    $statusResponse = $null
    $lastStatus = ''
    $consecutivePollErrors = 0
    $maxConsecutivePollErrors = 3

    while ($true) {
        try {
            $statusResponse = Get-ApplicationSubmissionStatus -AppId $ProductId -SubmissionId $submissionId -NoStatus
            $consecutivePollErrors = 0
        } catch {
            $consecutivePollErrors++
            $errMsg = Redact-Secrets $_.Exception.Message
            if ($consecutivePollErrors -ge $maxConsecutivePollErrors -or (Get-Date) -ge $deadline) {
                $warnMsg = "Store submission $submissionId was committed, but polling its status failed ($errMsg). Monitor progress at $portalUrl"
                if ($env:GITHUB_ACTIONS -eq 'true') {
                    Write-Host "::warning::$warnMsg"
                } else {
                    Write-Warning $warnMsg
                }
                return
            }
            Write-Host "Transient error polling submission $submissionId status ($consecutivePollErrors/$maxConsecutivePollErrors): $errMsg"
        }

        if ($statusResponse) {
            if ($statusResponse.status -ne $lastStatus) {
                Write-Host "Store submission $submissionId status: $($statusResponse.status)"
                $lastStatus = $statusResponse.status
            }
            if ($statusResponse.status -notin $pendingCommitStatuses) {
                break
            }
        }

        $remaining = [int][math]::Ceiling(($deadline - (Get-Date)).TotalSeconds)
        if ($remaining -le 0) {
            break
        }
        Start-Sleep -Seconds ([math]::Min($CommitPollIntervalSeconds, $remaining))
    }

    if (-not $statusResponse -or $statusResponse.status -in $pendingCommitStatuses) {
        $currentStatus = if ($statusResponse) { $statusResponse.status } else { 'Unknown' }
        $warnMsg = "Store submission $submissionId was committed and is still in '$currentStatus' after ${CommitPollTimeoutSeconds}s. Partner Center is processing it asynchronously; monitor progress at $portalUrl"
        if ($env:GITHUB_ACTIONS -eq 'true') {
            Write-Host "::warning::$warnMsg"
        } else {
            Write-Warning $warnMsg
        }
        return
    }

    if ($acceptedStatuses -notcontains $statusResponse.status) {
        $detailErrors = @()
        if ($statusResponse.statusDetails -and $statusResponse.statusDetails.errors) {
            $detailErrors = @($statusResponse.statusDetails.errors | ForEach-Object { "$($_.code): $(Redact-Secrets $_.details)" })
        }
        $suffix = if ($detailErrors.Count -gt 0) { " Errors: $($detailErrors -join ' | ')" } else { '' }
        throw "Store submission $submissionId did not enter certification (Status='$($statusResponse.status)').$suffix"
    }

    try {
        $submission = Get-ApplicationSubmission -AppId $ProductId -SubmissionId $submissionId -NoStatus
        $packages = @($submission.applicationPackages | Where-Object fileStatus -ne 'PendingDelete')
        $pkgSummary = ($packages | ForEach-Object { "$($_.fileName) ($($_.version)/$($_.fileStatus))" }) -join ', '
        $locales = ($submission.listings.PSObject.Properties.Name | Sort-Object) -join ', '
        Write-Host "Store submission $submissionId committed: Status=$($statusResponse.status); Locales=[$locales]; Packages=[$pkgSummary]"
    } catch {
        Write-Host "Store submission $submissionId committed: Status=$($statusResponse.status) ($portalUrl)"
    }
} catch {
    throw (Redact-Secrets $_.Exception.Message)
}
