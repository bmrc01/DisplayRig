# Publishes DisplayRig Microsoft Store listings using StoreBroker.
# Updates ONLY listings by default (preserving pricing, markets, visibility, and packages) with Manual publish mode.
param(
    [string]$ProductId = $(if ($env:MSSTORE_PRODUCT_ID) { $env:MSSTORE_PRODUCT_ID } else { '9P0VGMPCNXVK' }),
    [string]$TenantId = $env:MSSTORE_TENANT_ID,
    [string]$ClientId = $(if ($env:MSSTORE_CLIENT_ID) { $env:MSSTORE_CLIENT_ID } else { $env:MSSTORE_RELEASE_CLIENT_ID }),
    [string]$ClientSecret = $(if ($env:MSSTORE_CLIENT_SECRET) { $env:MSSTORE_CLIENT_SECRET } else { $env:MSSTORE_RELEASE_CLIENT_SECRET }),
    [string]$OutPath = 'target/store',
    [string]$OutName = 'DisplayRig',
    [ValidateSet('Manual', 'Immediate')]
    [string]$PublishMode = 'Manual',
    [switch]$Commit
)

$ErrorActionPreference = 'Stop'

if ($ProductId -cne '9P0VGMPCNXVK' -or -not $TenantId -or -not $ClientId -or -not $ClientSecret) {
    throw 'Missing StoreBroker credentials (ProductId, TenantId, ClientId, ClientSecret).'
}

& (Join-Path $PSScriptRoot 'build-store-listing.ps1') -OutPath $OutPath -OutName $OutName

$global:SBDisableTelemetry = $true
Import-Module StoreBroker -ErrorAction Stop

$secureSecret = ConvertTo-SecureString $ClientSecret -AsPlainText -Force
$credential = New-Object System.Management.Automation.PSCredential($ClientId, $secureSecret)
Set-StoreBrokerAuthentication -TenantId $TenantId -Credential $credential

$app = Get-Application -AppId $ProductId -NoStatus
if ($app.id -ne $ProductId -or $app.packageIdentityName -cne 'bmrc.DisplayRig') {
    throw "Unexpected Partner Center product: $($app.id) / $($app.packageIdentityName)"
}
if ($null -ne $app.pendingApplicationSubmission) {
    throw "Pending submission ($($app.pendingApplicationSubmission.id)) already exists in Partner Center. Resolve it first."
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$fullOutPath = Join-Path $repoRoot $OutPath
$jsonPath = Join-Path $fullOutPath "$OutName.json"
$zipPath = Join-Path $fullOutPath "$OutName.zip"

# The second return value is the signed Azure Blob upload URL; never log it.
$submissionId, $null = Update-ApplicationSubmission `
    -AppId $ProductId `
    -SubmissionDataPath $jsonPath `
    -PackagePath $zipPath `
    -UpdateListings `
    -TargetPublishMode $PublishMode `
    -NoStatus

Write-Host "Updated Store submission $submissionId (PublishMode=$PublishMode)."

if ($Commit) {
    Complete-ApplicationSubmission -AppId $ProductId -SubmissionId $submissionId -NoStatus
    Write-Host "Committed Store submission $submissionId for certification (PublishMode=$PublishMode)."
} else {
    Write-Host "Submission $submissionId left uncommitted (pass -Commit to submit for certification)."
}
