# Run only after verifying the artifact on the protected GitHub runner.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:PRODUCT_ID -cne '9P0VGMPCNXVK' -or !$env:SELLER_ID -or
    !$env:CLIENT_SECRET -or !$env:CLIENT_ID -or $env:TENANT_ID -notmatch '^[a-z0-9.-]+$' -or
    $env:RELEASE_TAG -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
    throw 'Invalid Store configuration or release tag.'
}
$file = Get-Item -LiteralPath "submission/DisplayRig-$($env:RELEASE_TAG.Substring(1))-x64.msix"

msstore reconfigure --tenantId $env:TENANT_ID --sellerId $env:SELLER_ID --clientId $env:CLIENT_ID --clientSecret $env:CLIENT_SECRET

function Read-StoreJson([string[]]$Lines) {
    # CLI 0.4.5 emits pretty JSON after progress text. Never log signed URLs.
    $start = [Array]::IndexOf($Lines, '{')
    $end = [Array]::LastIndexOf($Lines, '}')
    if ($start -lt 0 -or $end -le $start) { throw 'Expected JSON from the Store CLI.' }
    try {
        ConvertFrom-Json -InputObject ($Lines[$start..$end] -join "`n")
    } catch { throw 'Invalid Store CLI response.' }
}

function Test-StoreDraft {
    $draft = Read-StoreJson @(msstore submission get $env:PRODUCT_ID 2>$null)
    if ($draft.Status -ne 'PendingCommit') { throw 'Expected a draft awaiting commit.' }
    $packages = @($draft.ApplicationPackages | Where-Object FileStatus -ne 'PendingDelete')
    if ($packages.Count -ne 1 -or $packages[0].FileName -cne $file.Name -or
        $packages[0].FileStatus -notin 'PendingUpload','Uploaded') {
        throw 'Draft packages do not match the verified release artifact.'
    }
    Write-Host "Store API confirmed $($file.Name) in PendingCommit draft ($($packages[0].FileStatus))."
}

# CLI 0.4.5 can delete an existing submission even with --noCommit.
# Check immediately before publish. Avoid concurrent edits in Partner Center.
$app = Read-StoreJson @(msstore apps get $env:PRODUCT_ID)
if ($app.id -ne $env:PRODUCT_ID -or $app.packageIdentityName -cne 'bmrc.DisplayRig' -or
    !$app.lastPublishedApplicationSubmission.id -or
    !$app.PSObject.Properties['PendingApplicationSubmission']) {
    throw 'Expected the published DisplayRig product.'
}
if ($env:VERIFY_ONLY -eq 'true') {
    if (!$app.PendingApplicationSubmission.Id) { throw 'No pending draft to verify.' }
    Test-StoreDraft
    return
}
if ($env:VERIFY_ONLY -ne 'false') { throw 'Expected an explicit Store operation.' }
if ($null -ne $app.pendingApplicationSubmission) {
    throw 'Pending submission found. Review it in Partner Center before retrying.'
}
Write-Host 'Verified DisplayRig access. No pending submission.'
# The CLI can include signed upload URLs in error messages. Keep raw output off CI logs.
try {
    $result = msstore publish $file.FullName --appId $env:PRODUCT_ID --noCommit 2>&1
} catch {
    throw 'Store draft upload failed. Inspect Partner Center before retrying.'
}
Write-Host 'Microsoft Store CLI completed the draft upload without committing.'
Test-StoreDraft
